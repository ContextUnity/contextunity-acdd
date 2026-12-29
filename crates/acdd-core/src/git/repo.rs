//! Git repository root validation and revision/commit/tree OID resolution.

use super::error::{GitError, Result};
use super::exec::git_command;
use std::path::{Path, PathBuf};

pub(super) fn bytes_to_path_exact(raw: &[u8]) -> Result<PathBuf> {
    if raw.is_empty() {
        return Err(GitError::msg(
            "TASK_GIT_DIR_INVALID: empty Git path response",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(PathBuf::from(std::ffi::OsStr::from_bytes(raw)))
    }
    #[cfg(not(unix))]
    {
        let s = std::str::from_utf8(raw).map_err(|e| {
            GitError::msg(format!(
                "TASK_GIT_DIR_INVALID: non-UTF-8 Git path response: {e}"
            ))
        })?;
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
        return Err(GitError::msg(format!(
            "TASK_GIT_DIR_INVALID: {}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    let bytes = strip_line_ending(&output.stdout);
    let path = bytes_to_path_exact(bytes)?;
    // allow-discard: preserve git rev-parse output if path cannot be canonicalized
    Ok(crate::fs::canonicalize_path(&path).unwrap_or(path))
}

/// Validates a Git revision string against option injection and control characters.
pub(super) fn validate_git_rev(rev: &str) -> Result<&str> {
    let trimmed = rev.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.contains(['\0', '\n', '\r']) {
        return Err(GitError::msg(format!("invalid git revision '{rev}'")));
    }
    Ok(trimmed)
}

/// Verifies that `worktree` is a Git repository or linked worktree root (rejecting nested ancestor-only directories).
pub fn ensure_git_repo(worktree: &Path) -> Result<()> {
    let canon_root = crate::fs::canonicalize_path(worktree).map_err(|e| {
        GitError::msg(format!(
            "GIT_REPO_REQUIRED: workspace root does not exist: {e}"
        ))
    })?;
    let toplevel = git_rev_parse_path_exact(worktree, "--show-toplevel")
        .map_err(|_| GitError::msg("GIT_REPO_REQUIRED: Git analysis requires a Git repository"))?;
    if toplevel != canon_root {
        return Err(GitError::msg(
            "GIT_REPO_REQUIRED: workspace root is nested inside an ancestor Git repository",
        ));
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
        return Err(GitError::msg(format!(
            "git rev-parse HEAD failed in '{}': {}",
            worktree.display(),
            stderr.trim()
        )));
    }
    let oid = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    Ok((!oid.is_empty()).then_some(oid))
}

/// Returns the subset of `oids` (short or full SHA-1/SHA-256 hex commit IDs) that are ancestors of `HEAD`.
/// Uses one `cat-file --batch-check` plus a streaming `rev-list HEAD` scan that exits as soon as all OIDs match.
pub fn git_commits_in_head_ancestry(
    worktree: &Path,
    oids: &[&str],
) -> Result<std::collections::HashSet<String>> {
    use crate::contracts::ids::GitOid;
    use std::collections::{HashMap, HashSet};
    let mut query_input = String::new();
    let mut unique: Vec<&str> = Vec::new();
    let mut seen = HashSet::new();
    for &oid in oids {
        let is_valid = GitOid::new(oid).is_ok()
            || (oid.len() >= 4 && oid.len() < 64 && oid.bytes().all(|b| b.is_ascii_hexdigit()));
        if is_valid && seen.insert(oid) {
            unique.push(oid);
            query_input.push_str(oid);
            query_input.push_str("^{commit}\n");
        }
    }
    if unique.is_empty() {
        return Ok(HashSet::new());
    }
    let check_out = super::exec::run_git_bounded_with_token(
        worktree,
        &["cat-file", "--batch-check=%(objectname) %(objecttype)"],
        super::exec::GitExecOpts {
            stdin_bytes: Some(query_input.as_bytes()),
            read_only: true,
            ..super::exec::GitExecOpts::default()
        },
    )?;
    if !check_out.status.success() {
        return Ok(HashSet::new());
    }
    let mut resolved: HashMap<String, Vec<String>> = HashMap::new();
    for (orig, line) in unique
        .iter()
        .zip(String::from_utf8_lossy(&check_out.stdout).lines())
    {
        if let Some(full) = line.strip_suffix(" commit") {
            resolved
                .entry(full.to_owned())
                .or_default()
                .push((*orig).to_owned());
        }
    }
    if resolved.is_empty() {
        return Ok(HashSet::new());
    }
    let mut ancestors = HashSet::new();
    let mut cmd = super::exec::base_git_command(worktree)?;
    cmd.args(["rev-list", "HEAD"])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    let mut child = cmd
        .spawn()
        .map_err(|e| GitError::msg(format!("failed to spawn git rev-list HEAD: {e}")))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| GitError::msg("missing git stdout pipe"))?;
    let mut reader = std::io::BufReader::new(stdout);
    let mut line = String::new();
    let mut stopped_early = false;
    while std::io::BufRead::read_line(&mut reader, &mut line)? > 0 {
        if let Some(origs) = resolved.remove(line.trim_end_matches(['\r', '\n'])) {
            ancestors.extend(origs);
            if resolved.is_empty() {
                stopped_early = true;
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "child may already have exited before kill"
                )]
                let _ = child.kill();
                break;
            }
        }
        line.clear();
    }
    let status = child.wait()?;
    if !stopped_early && !status.success() {
        return Ok(HashSet::new());
    }
    Ok(ancestors)
}
