//! Leaf Git subprocess execution, trailer formatting, and failpoint helpers for `git_ops`.

use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::temp::ScopedTempDir;
use std::path::Path;
use std::process::Output;

pub(super) fn create_scoped_temp_dir(prefix: &str) -> Result<ScopedTempDir, AcddError> {
    ScopedTempDir::create(prefix).map_err(|err| {
        AcddError::new(
            ErrorCode::ExternalGitDrift,
            format!("failed creating temporary directory '{prefix}': {err}"),
        )
    })
}

pub(super) fn run_git_raw(
    worktree: &Path,
    args: &[&str],
    index_file: Option<&Path>,
    extra_env: &[(&str, &str)],
    stdin_bytes: Option<&[u8]>,
) -> Result<Output, AcddError> {
    let output = if index_file.is_none() && extra_env.is_empty() && stdin_bytes.is_none() {
        acdd_core::git::git_command(worktree, args)
    } else {
        acdd_core::git::run_git_raw(worktree, args, index_file, extra_env, stdin_bytes)
    };
    output.map_err(|err| AcddError::new(ErrorCode::ExternalGitDrift, err.to_string()))
}

pub(super) fn run_git_stdout(
    worktree: &Path,
    args: &[&str],
    index_file: Option<&Path>,
    error_code: ErrorCode,
) -> Result<String, AcddError> {
    let output = run_git_checked(worktree, args, index_file, None, error_code)?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

pub(super) fn run_git_checked(
    worktree: &Path,
    args: &[&str],
    index_file: Option<&Path>,
    stdin_bytes: Option<&[u8]>,
    error_code: ErrorCode,
) -> Result<Output, AcddError> {
    run_git_checked_with_env(worktree, args, index_file, &[], stdin_bytes, error_code)
}

pub(super) fn run_git_checked_with_env(
    worktree: &Path,
    args: &[&str],
    index_file: Option<&Path>,
    extra_env: &[(&str, &str)],
    stdin_bytes: Option<&[u8]>,
    error_code: ErrorCode,
) -> Result<Output, AcddError> {
    let output = run_git_raw(worktree, args, index_file, extra_env, stdin_bytes)?;
    if !output.status.success() {
        return Err(AcddError::new(
            error_code,
            acdd_core::git::format_git_failure(args, worktree, &output),
        ));
    }
    Ok(output)
}

/// Run a git command emitting NUL-separated paths (`-z`) and return them as lossy UTF-8 strings.
pub(super) fn git_z_path_list(worktree: &Path, args: &[&str]) -> Result<Vec<String>, AcddError> {
    let out = run_git_checked(worktree, args, None, None, ErrorCode::ExternalGitDrift)?;
    Ok(out
        .stdout
        .split(|b| *b == 0)
        .filter(|r| !r.is_empty())
        .map(|r| String::from_utf8_lossy(r).into_owned())
        .collect())
}
