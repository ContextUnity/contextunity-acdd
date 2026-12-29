//! Scrubbed Git subprocess execution primitives (`INV-GIT-SINGLE-OWNER`).

use super::error::{GitError, Result};
use crate::platform::styx::ShutdownToken;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

/// Default timeout for bounded read-only Git subprocesses.
pub(super) const DEFAULT_GIT_TIMEOUT: Duration = Duration::from_secs(60);
/// Default stdout cap for bounded Git subprocesses.
pub(super) const DEFAULT_GIT_MAX_STDOUT_BYTES: usize = 128 * 1024 * 1024;
const MAX_STDERR_BYTES: u64 = 64 * 1024;

/// Git environment variables cleared before invoking `git` in an explicit worktree.
///
/// Prevents inherited hook, config, diff, pager, or worktree variables from redirecting
/// subprocesses to the wrong repository or executing external commands.
const STRIPPED_GIT_ENV_VARS: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PREFIX",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_EXTERNAL_DIFF",
    "GIT_DIFF_OPTS",
    "GIT_PAGER",
    "GIT_LITERAL_PATHSPECS",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_SSH_COMMAND",
];

/// Removes inherited Git repository-override environment variables from `cmd`.
pub fn scrub_git_env(cmd: &mut Command) {
    for key in STRIPPED_GIT_ENV_VARS {
        cmd.env_remove(key);
    }
}

/// Builds a `git` [`Command`] bound to `worktree` with inherited Git override variables cleared,
/// interactive prompts disabled, and C locale enforced.
pub(super) fn base_git_command(worktree: &Path) -> Result<Command> {
    if !worktree.exists() {
        return Err(GitError::msg(format!(
            "TASK_GIT_WORKTREE_MISSING: worktree '{}' does not exist on disk",
            worktree.display()
        )));
    }
    let mut cmd = Command::new("git");
    cmd.current_dir(worktree);
    scrub_git_env(&mut cmd);
    cmd.env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C");
    Ok(cmd)
}

/// Options governing bounded Git subprocess execution.
#[derive(Clone, Copy)]
pub(super) struct GitExecOpts<'a> {
    pub index_file: Option<&'a Path>,
    pub extra_env: &'a [(&'a str, &'a str)],
    pub stdin_bytes: Option<&'a [u8]>,
    pub read_only: bool,
    pub max_stdout_bytes: usize,
    pub timeout: Duration,
    pub shutdown: Option<&'a ShutdownToken>,
}

impl Default for GitExecOpts<'_> {
    fn default() -> Self {
        Self {
            index_file: None,
            extra_env: &[],
            stdin_bytes: None,
            read_only: false,
            max_stdout_bytes: DEFAULT_GIT_MAX_STDOUT_BYTES,
            timeout: DEFAULT_GIT_TIMEOUT,
            shutdown: None,
        }
    }
}

/// Executes `git` in `worktree` with scrubbed Git env, optional `GIT_INDEX_FILE`, extra env vars, and optional `stdin` bytes.
pub fn run_git_raw(
    worktree: &Path,
    args: &[&str],
    index_file: Option<&Path>,
    extra_env: &[(&str, &str)],
    stdin_bytes: Option<&[u8]>,
) -> Result<Output> {
    run_git_bounded_with_token(
        worktree,
        args,
        GitExecOpts {
            index_file,
            extra_env,
            stdin_bytes,
            ..GitExecOpts::default()
        },
    )
}

/// Executes `git` with bounded stdout/stderr capture, wall-clock timeout, optional
/// `GIT_OPTIONAL_LOCKS=0`, and cooperative [`ShutdownToken`] cancellation.
pub(super) fn run_git_bounded_with_token(
    worktree: &Path,
    args: &[&str],
    opts: GitExecOpts<'_>,
) -> Result<Output> {
    if opts.shutdown.is_some_and(ShutdownToken::is_cancelled) {
        return Err(GitError::msg("git execution cancelled by ShutdownToken"));
    }
    let mut cmd = build_exec_command(worktree, args, &opts)?;
    let mut child = cmd.spawn().map_err(|e| {
        GitError::msg(format!(
            "failed to spawn git {:?} in '{}': {e}",
            args,
            worktree.display()
        ))
    })?;
    let stdin = child.stdin.take();
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| GitError::msg("missing git stdout pipe"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| GitError::msg("missing git stderr pipe"))?;
    let (status, abort_reason, stdout_bytes, overflowed, stderr_bytes) =
        std::thread::scope(|scope| {
            let writer = opts.stdin_bytes.map(|bytes| {
                scope.spawn(move || -> Result<()> {
                    if let Some(mut pipe) = stdin {
                        pipe.write_all(bytes).map_err(|e| {
                            GitError::msg(format!(
                                "failed to write stdin to git {:?} in '{}': {e}",
                                args,
                                worktree.display()
                            ))
                        })?;
                    }
                    Ok(())
                })
            });
            let stderr_reader = scope.spawn(move || drain_bounded_stderr(stderr));
            let stdout_reader =
                scope.spawn(move || read_bounded_stdout(stdout, opts.max_stdout_bytes));
            let (status, abort_reason) = wait_for_child(&mut child, opts.timeout, opts.shutdown)?;
            let (stdout_bytes, overflowed) = stdout_reader
                .join()
                .map_err(|_| GitError::msg("git stdout reader thread panicked"))??;
            let stderr_bytes = stderr_reader
                .join()
                .map_err(|_| GitError::msg("git stderr reader thread panicked"))?;
            if let Some(w) = writer {
                let write_res = w
                    .join()
                    .map_err(|_| GitError::msg("git stdin writer thread panicked"))?;
                if abort_reason.is_none() && !overflowed {
                    write_res?;
                }
            }
            Ok::<_, GitError>((status, abort_reason, stdout_bytes, overflowed, stderr_bytes))
        })?;

    if let Some(reason) = abort_reason {
        return Err(GitError::msg(format!(
            "{reason} for git {:?} in '{}'",
            args,
            worktree.display()
        )));
    }
    if overflowed {
        return Err(GitError::msg(format!(
            "Git output exceeds the {}-byte work budget",
            opts.max_stdout_bytes
        )));
    }
    Ok(Output {
        status,
        stdout: stdout_bytes,
        stderr: stderr_bytes,
    })
}

fn build_exec_command(worktree: &Path, args: &[&str], opts: &GitExecOpts<'_>) -> Result<Command> {
    let mut cmd = base_git_command(worktree)?;
    cmd.args(args);
    if opts.read_only {
        cmd.env("GIT_OPTIONAL_LOCKS", "0");
    }
    if let Some(index) = opts.index_file {
        cmd.env("GIT_INDEX_FILE", index);
    }
    for &(k, v) in opts.extra_env {
        cmd.env(k, v);
    }
    cmd.stdin(if opts.stdin_bytes.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    Ok(cmd)
}

fn drain_bounded_stderr(mut stderr: std::process::ChildStderr) -> Vec<u8> {
    let mut err = Vec::new();
    let mut buf = [0u8; 4096];
    let max = usize::try_from(MAX_STDERR_BYTES).unwrap_or(usize::MAX);
    while let Ok(n) = stderr.read(&mut buf) {
        if n == 0 {
            break;
        }
        let rem = max.saturating_sub(err.len());
        if rem > 0 {
            err.extend_from_slice(&buf[..n.min(rem)]);
        }
    }
    err
}

fn read_bounded_stdout(
    mut stdout: std::process::ChildStdout,
    max_stdout: usize,
) -> Result<(Vec<u8>, bool)> {
    let mut out = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = stdout.read(&mut chunk)?;
        if n == 0 {
            return Ok((out, false));
        }
        if out.len().saturating_add(n) > max_stdout {
            return Ok((out, true));
        }
        out.extend_from_slice(&chunk[..n]);
    }
}

fn wait_for_child(
    child: &mut std::process::Child,
    timeout: Duration,
    shutdown: Option<&ShutdownToken>,
) -> Result<(std::process::ExitStatus, Option<&'static str>)> {
    let deadline = Instant::now() + timeout;
    loop {
        if shutdown.is_some_and(ShutdownToken::is_cancelled) {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "child may already have exited before kill"
            )]
            let _ = child.kill();
            return Ok((
                child.wait()?,
                Some("git execution cancelled by ShutdownToken"),
            ));
        }
        if Instant::now() >= deadline {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "child may already have exited before kill"
            )]
            let _ = child.kill();
            return Ok((child.wait()?, Some("git execution timed out")));
        }
        if let Some(st) = child.try_wait()? {
            return Ok((st, None));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Formats a git command failure message from stderr (falling back to stdout).
pub fn format_git_failure(args: &[&str], worktree: &Path, output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let detail = if !stderr.is_empty() { stderr } else { stdout };
    format!(
        "git {:?} failed in '{}': {detail}",
        args,
        worktree.display()
    )
}

/// Runs a git command in the specified working directory with Git override env vars scrubbed.
pub fn git_command(worktree: &Path, args: &[&str]) -> Result<Output> {
    run_git_raw(worktree, args, None, &[], None)
}

/// Reads non-empty UTF-8-lossy standard output from a successful Git command.
pub(super) fn git_stdout(worktree: &Path, args: &[&str], error_code: &str) -> Result<String> {
    let output = git_command(worktree, args)?;
    if !output.status.success() {
        return Err(GitError::msg(format!(
            "{error_code}: {}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if value.is_empty() {
        return Err(GitError::msg(format!("{error_code}: empty Git response")));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_git_env_removes_all_override_vars() {
        const EXPECTED: &str = "\
            GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_COMMON_DIR GIT_OBJECT_DIRECTORY \
            GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_PREFIX GIT_CONFIG_PARAMETERS \
            GIT_CONFIG_COUNT GIT_EXTERNAL_DIFF GIT_DIFF_OPTS GIT_PAGER \
            GIT_LITERAL_PATHSPECS GIT_NO_REPLACE_OBJECTS GIT_SSH_COMMAND";
        let mut cmd = Command::new("git");
        for key in EXPECTED.split_whitespace() {
            cmd.env(key, "poison");
        }
        scrub_git_env(&mut cmd);
        let envs: Vec<_> = cmd.get_envs().collect();
        for key in EXPECTED.split_whitespace() {
            let entry = envs.iter().find(|(k, _)| *k == std::ffi::OsStr::new(key));
            assert_eq!(entry, Some(&(std::ffi::OsStr::new(key), None)), "{key}");
        }
    }
}
