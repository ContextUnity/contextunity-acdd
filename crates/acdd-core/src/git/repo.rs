//! Git repository root validation and revision/commit/tree OID resolution.

use super::error::{GitError, Result};
use super::exec::{git_command, run_git_raw};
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

/// Returns the subset of `oids` (short or full hex commit IDs) that are ancestors of `HEAD`.
/// Uses one `cat-file --batch-check` plus at most one `rev-list HEAD` call regardless of batch size.
pub fn git_commits_in_head_ancestry(
    worktree: &Path,
    oids: &[&str],
) -> Result<std::collections::HashSet<String>> {
    use std::collections::{HashMap, HashSet};
    let mut query_input = String::new();
    let mut unique: Vec<&str> = Vec::new();
    let mut seen = HashSet::new();
    for &oid in oids {
        if (4..=40).contains(&oid.len())
            && oid.bytes().all(|b| b.is_ascii_hexdigit())
            && seen.insert(oid)
        {
            unique.push(oid);
            query_input.push_str(oid);
            query_input.push_str("^{commit}\n");
        }
    }
    if unique.is_empty() {
        return Ok(HashSet::new());
    }
    let check_out = run_git_raw(
        worktree,
        &["cat-file", "--batch-check=%(objectname) %(objecttype)"],
        None,
        &[],
        Some(query_input.as_bytes()),
    )?;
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
    let rev_out = run_git_raw(worktree, &["rev-list", "HEAD"], None, &[], None)?;
    if !rev_out.status.success() {
        return Ok(HashSet::new());
    }
    let mut ancestors = HashSet::new();
    for sha in String::from_utf8_lossy(&rev_out.stdout).lines() {
        if let Some(origs) = resolved.remove(sha) {
            ancestors.extend(origs);
            if resolved.is_empty() {
                break;
            }
        }
    }
    Ok(ancestors)
}
