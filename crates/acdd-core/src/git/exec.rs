//! Scrubbed Git subprocess execution primitives (`INV-GIT-SINGLE-OWNER`).

use super::error::{GitError, Result};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

/// Git environment variables cleared before invoking `git` in an explicit worktree.
///
/// Prevents inherited hook or worktree variables (such as `GIT_DIR` or `GIT_INDEX_FILE`
/// during `pre-commit` hooks) from redirecting subprocesses to the wrong repository.
const STRIPPED_GIT_ENV_VARS: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PREFIX",
];

/// Removes inherited Git repository-override environment variables from `cmd`.
pub fn scrub_git_env(cmd: &mut Command) {
    for key in STRIPPED_GIT_ENV_VARS {
        cmd.env_remove(key);
    }
}

/// Builds a `git` [`Command`] bound to `worktree` with inherited Git override variables cleared.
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
    Ok(cmd)
}

/// Executes `git` in `worktree` with scrubbed Git env, optional `GIT_INDEX_FILE`, extra env vars, and optional `stdin` bytes.
pub fn run_git_raw(
    worktree: &Path,
    args: &[&str],
    index_file: Option<&Path>,
    extra_env: &[(&str, &str)],
    stdin_bytes: Option<&[u8]>,
) -> Result<Output> {
    let mut cmd = base_git_command(worktree)?;
    cmd.args(args);
    if let Some(index) = index_file {
        cmd.env("GIT_INDEX_FILE", index);
    }
    for &(k, v) in extra_env {
        cmd.env(k, v);
    }
    if let Some(bytes) = stdin_bytes {
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| {
            GitError::msg(format!(
                "failed to spawn git {:?} in '{}': {e}",
                args,
                worktree.display()
            ))
        })?;
        let stdin = child.stdin.take();
        std::thread::scope(|scope| {
            let writer = scope.spawn(|| -> Result<()> {
                if let Some(mut stdin) = stdin {
                    stdin.write_all(bytes).map_err(|e| {
                        GitError::msg(format!(
                            "failed to write stdin to git {:?} in '{}': {e}",
                            args,
                            worktree.display()
                        ))
                    })?;
                }
                Ok(())
            });
            let output = child.wait_with_output().map_err(|e| {
                GitError::msg(format!(
                    "failed waiting on git {:?} in '{}': {e}",
                    args,
                    worktree.display()
                ))
            });
            writer.join().expect("git stdin writer panicked")?;
            output
        })
    } else {
        cmd.output().map_err(|e| {
            GitError::msg(format!(
                "failed to execute git {:?} in '{}': {e}",
                args,
                worktree.display()
            ))
        })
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

/// Executes `git` via [`run_git_raw`] and returns trimmed UTF-8-lossy stdout on exit code 0.
pub(super) fn run_git_stdout(
    worktree: &Path,
    args: &[&str],
    index_file: Option<&Path>,
    extra_env: &[(&str, &str)],
    stdin_bytes: Option<&[u8]>,
) -> Result<String> {
    let output = run_git_raw(worktree, args, index_file, extra_env, stdin_bytes)?;
    if !output.status.success() {
        return Err(GitError::msg(format_git_failure(args, worktree, &output)));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Runs a git command in the specified working directory with Git override env vars scrubbed.
pub fn git_command(worktree: &Path, args: &[&str]) -> Result<Output> {
    run_git_raw(worktree, args, None, &[], None)
}

/// Reads non-empty UTF-8-lossy standard output from a successful Git command.
pub fn git_stdout(worktree: &Path, args: &[&str], error_code: &str) -> Result<String> {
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
