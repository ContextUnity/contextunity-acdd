//! Git repository root validation and revision/commit/tree OID resolution.

use super::exec::git_command;
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

pub(super) fn bytes_to_path_exact(raw: &[u8]) -> Result<PathBuf> {
    if raw.is_empty() {
        bail!("TASK_GIT_DIR_INVALID: empty Git path response");
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(PathBuf::from(std::ffi::OsStr::from_bytes(raw)))
    }
    #[cfg(not(unix))]
    {
        let s = std::str::from_utf8(raw)
            .context("TASK_GIT_DIR_INVALID: non-UTF-8 Git path response")?;
        Ok(PathBuf::from(s))
    }
}

pub(super) fn strip_line_ending(bytes: &[u8]) -> &[u8] {
    #[cfg(windows)]
    let bytes = bytes.strip_suffix(b"\r\n").unwrap_or(bytes);
    bytes.strip_suffix(b"\n").unwrap_or(bytes)
}

pub(super) fn git_rev_parse_path_exact(worktree: &Path, flag: &str) -> Result<PathBuf> {
    let output = git_command(worktree, &["rev-parse", "--path-format=absolute", flag])?;
    if !output.status.success() {
        bail!(
            "TASK_GIT_DIR_INVALID: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let bytes = strip_line_ending(&output.stdout);
    let path = bytes_to_path_exact(bytes)?;
    Ok(path.canonicalize().unwrap_or(path))
}

/// Validates a Git revision string against option injection and control characters.
pub(super) fn validate_git_rev(rev: &str) -> Result<&str> {
    let trimmed = rev.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.contains(['\0', '\n', '\r']) {
        bail!("invalid git revision '{rev}'");
    }
    Ok(trimmed)
}

/// Verifies that `worktree` is a Git repository or linked worktree root (rejecting nested ancestor-only directories).
pub fn ensure_git_repo(worktree: &Path) -> Result<()> {
    let canon_root = worktree
        .canonicalize()
        .context("GIT_REPO_REQUIRED: workspace root does not exist")?;
    let toplevel = git_rev_parse_path_exact(worktree, "--show-toplevel").map_err(|_| {
        anyhow::anyhow!("GIT_REPO_REQUIRED: Git analysis requires a Git repository")
    })?;
    if toplevel != canon_root {
        bail!("GIT_REPO_REQUIRED: workspace root is nested inside an ancestor Git repository");
    }
    Ok(())
}

/// Resolves `HEAD` to a commit OID, or returns `Ok(None)` for a confirmed unborn repository.
pub fn git_head_oid(worktree: &Path) -> Result<Option<String>> {
    ensure_git_repo(worktree)?;
    let output = git_command(worktree, &["rev-parse", "--verify", "-q", "HEAD^{commit}"])?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if output.status.code() == Some(1) && stderr.trim().is_empty() {
            return Ok(None);
        }
        anyhow::bail!(
            "git rev-parse HEAD failed in '{}': {}",
            worktree.display(),
            stderr.trim()
        );
    }
    let oid = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    Ok((!oid.is_empty()).then_some(oid))
}
