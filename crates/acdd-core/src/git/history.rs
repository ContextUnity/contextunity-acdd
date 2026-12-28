//! Bounded Git history (`git log --name-status`), rename-aware status diffs, and tree listing.

use super::exec::{base_git_command, format_git_failure, git_stdout, run_git_raw, run_git_stdout};
use super::repo::{git_head_oid, validate_git_rev};
use super::error::{GitError, Result};
use crate::contracts::ids::CommitOid;
use crate::contracts::ids::GitOid;
use std::io::Read;
use std::path::Path;
use std::process::{Output, Stdio};

/// Single file entry from bounded `git log --name-status -z --find-renames`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitLogFileChange {
    pub status: String,
    pub path: String,
    pub old_path: Option<String>,
}

/// Single non-merge commit parsed from bounded `git log --name-status -z --find-renames`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitLogCommit {
    pub oid: String,
    pub changes: Vec<GitLogFileChange>,
}

impl GitLogCommit {
    fn push_change(&mut self, change: GitLogFileChange) {
        self.changes.push(change);
    }
}

/// Pinned bounded Git history snapshot returned by [`collect_bounded_log_name_status`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitLogSnapshot {
    pub head_oid: Option<CommitOid>,
    pub base_oid: Option<CommitOid>,
    pub commits: Vec<GitLogCommit>,
}

fn run_git_stdout_bounded(worktree: &Path, args: &[&str], max_bytes: usize) -> Result<Vec<u8>> {
    const MAX_STDERR_BYTES: u64 = 64 * 1024;
    let mut cmd = base_git_command(worktree)?;
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| {
        GitError::msg(format!(
            "failed to spawn git {:?} in '{}': {e}",
            args,
            worktree.display()
        ))
    })?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| GitError::msg("missing git stdout pipe"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| GitError::msg("missing git stderr pipe"))?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut overflowed = false;
    let stderr_bytes = std::thread::scope(|scope| -> Result<Vec<u8>> {
        let stderr_reader = scope.spawn(move || {
            let mut err = Vec::new();
            let read = stderr.take(MAX_STDERR_BYTES).read_to_end(&mut err);
            read.map_or_else(|_| Vec::new(), |_| err)
        });
        loop {
            let n = stdout.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            if buf.len().saturating_add(n) > max_bytes {
                overflowed = true;
                child.kill()?;
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        drop(stdout);
        Ok(stderr_reader.join().unwrap_or_default())
    })?;
    let status = child.wait()?;
    if overflowed {
        return Err(GitError::msg(format!(
            "Git output exceeds the {max_bytes}-byte work budget"
        )));
    }
    if !status.success() {
        let output = Output {
            status,
            stdout: buf,
            stderr: stderr_bytes,
        };
        return Err(GitError::msg(format_git_failure(args, worktree, &output)));
    }
    Ok(buf)
}

/// Collects bounded non-merge commit file changes via `git log --name-status -z --find-renames`.
///
/// Pins both `HEAD` and optional `base` commit OIDs, streams stdout up to `max_bytes` (killing
/// the subprocess immediately on overflow), and fails closed on non-Git or ancestor-only roots.
pub fn collect_bounded_log_name_status(
    worktree: &Path,
    base: Option<&str>,
    max_commits: usize,
    max_bytes: usize,
) -> Result<GitLogSnapshot> {
    let head_oid = git_head_oid(worktree)?
        .map(CommitOid::new)
        .transpose()
        .map_err(|e| GitError::msg(format!("invalid HEAD commit OID: {e}")))?;
    let base_oid = base
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|rev| {
            resolve_git_commit(worktree, rev)
                .and_then(|oid| CommitOid::new(oid).map_err(Into::into))
        })
        .transpose()?;
    let Some(ref head) = head_oid else {
        return Ok(GitLogSnapshot {
            head_oid,
            base_oid,
            commits: Vec::new(),
        });
    };
    if max_commits == 0 {
        return Ok(GitLogSnapshot {
            head_oid,
            base_oid,
            commits: Vec::new(),
        });
    }
    let range = match base_oid {
        Some(ref b) => format!("{b}..{head}"),
        None => head.as_str().to_owned(),
    };
    let limit_arg = format!("-n{max_commits}");
    let args = [
        "--no-pager",
        "log",
        "--no-merges",
        "--name-status",
        "-z",
        "--find-renames",
        "--format=%x1e%H",
        &limit_arg,
        &range,
    ];
    let stdout = run_git_stdout_bounded(worktree, &args, max_bytes)?;
    Ok(GitLogSnapshot {
        head_oid,
        base_oid,
        commits: parse_log_name_status_z(&stdout)?,
    })
}

fn parse_log_name_status_z(bytes: &[u8]) -> Result<Vec<GitLogCommit>> {
    let mut commits = Vec::new();
    let mut current: Option<GitLogCommit> = None;
    let mut iter = bytes.split(|&b| b == 0);
    while let Some(raw) = iter.next() {
        if raw.is_empty() {
            continue;
        }
        let trimmed = raw.strip_prefix(b"\n").unwrap_or(raw);
        if let Some(oid_bytes) = trimmed.strip_prefix(b"\x1e") {
            if let Some(commit) = current.take() {
                commits.push(commit);
            }
            let oid = std::str::from_utf8(oid_bytes)
                .map_err(|e| GitError::msg(format!("Git log commit OID must be valid UTF-8: {e}")))?
                .trim()
                .to_owned();
            current = Some(GitLogCommit {
                oid,
                changes: Vec::new(),
            });
            continue;
        }
        let status = std::str::from_utf8(trimmed)
            .map_err(|e| GitError::msg(format!("Git log status must be valid UTF-8: {e}")))?
            .trim();
        if status.is_empty() {
            continue;
        }
        let change = parse_name_status_entry(status, &mut iter)?;
        if let Some(commit) = current.as_mut() {
            commit.push_change(change);
        }
    }
    if let Some(commit) = current {
        commits.push(commit);
    }
    Ok(commits)
}

/// Parses the literal (untrimmed) path fields of one `--name-status -z` entry after its `status` field.
fn parse_name_status_entry<'a>(
    status: &str,
    fields: &mut impl Iterator<Item = &'a [u8]>,
) -> Result<GitLogFileChange> {
    let mut next_path = || -> Result<String> {
        let raw = fields
            .next()
            .ok_or_else(|| GitError::msg("Git returned an incomplete NUL-delimited path entry"))?;
        Ok(std::str::from_utf8(raw)
            .map_err(|e| GitError::msg(format!("Git path must be valid UTF-8: {e}")))?
            .to_owned())
    };
    let first = next_path()?;
    let (path, old_path) = if status.starts_with(['R', 'C']) {
        (next_path()?, Some(first))
    } else {
        (first, None)
    };
    Ok(GitLogFileChange {
        status: status.to_owned(),
        path,
        old_path,
    })
}

/// Tracked changes from `rev` to the working tree with Git rename detection (`R*` entries carry `old_path`).
pub fn git_diff_name_status(worktree: &Path, rev: &str) -> Result<Vec<GitLogFileChange>> {
    let args = [
        "diff",
        "--name-status",
        "-z",
        "-M",
        "--relative",
        validate_git_rev(rev)?,
        "--",
    ];
    let out = run_git_stdout_bounded(worktree, &args, 64 << 20)?;
    let mut fields = out.split(|&b| b == 0).filter(|f| !f.is_empty());
    let mut changes = Vec::new();
    while let Some(status) = fields.next() {
        let status = std::str::from_utf8(status)
            .map_err(|e| GitError::msg(format!("Git status must be valid UTF-8: {e}")))?;
        changes.push(parse_name_status_entry(status, &mut fields)?);
    }
    Ok(changes)
}

/// Parses a single `git ls-tree -z` record into `(mode, object_kind, oid, raw_path)`.
pub fn parse_ls_tree_z_record(record: &[u8]) -> Option<(String, String, String, &[u8])> {
    let tab = record.iter().position(|b| *b == b'\t')?;
    let header = String::from_utf8_lossy(&record[..tab]);
    let mut parts = header.split_whitespace();
    let mode = parts.next()?.to_owned();
    let kind = parts.next()?.to_owned();
    let oid = parts.next()?.to_owned();
    Some((mode, kind, oid, &record[tab + 1..]))
}

/// Git tree entry returned by [`list_git_tree_entries_multi`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitTreeEntry {
    /// Git file mode (`"100644"`, `"100755"`, `"120000"`, etc.).
    pub mode: String,
    /// Git blob object ID from `ls-tree`.
    pub oid: String,
    /// Exact raw repository-relative path bytes from `git ls-tree -z` (without `\` -> `/` rewriting).
    pub raw_path: Vec<u8>,
}

/// Validates and resolves `rev` to a commit OID inside `worktree`.
pub fn resolve_git_commit(worktree: &Path, rev: &str) -> Result<String> {
    let rev = validate_git_rev(rev)?;
    let spec = format!("{rev}^{{commit}}");
    git_stdout(
        worktree,
        &["rev-parse", "--verify", &spec],
        "GIT_BASE_INVALID",
    )
}

/// Validates and resolves `rev` to a commit OID or tree OID inside `worktree`.
pub fn resolve_git_tree_or_commit(worktree: &Path, rev: &str) -> Result<String> {
    let rev = validate_git_rev(rev)?;
    let commit_spec = format!("{rev}^{{commit}}");
    // allow-discard: not a commit; fall back to verifying as a tree object
    if let Ok(oid) = git_stdout(
        worktree,
        &["rev-parse", "--verify", "-q", &commit_spec],
        "GIT_BASE_INVALID",
    ) {
        return Ok(oid);
    }
    let tree_spec = format!("{rev}^{{tree}}");
    git_stdout(
        worktree,
        &["rev-parse", "--verify", &tree_spec],
        "GIT_BASE_INVALID",
    )
}

/// Resolve `tree_or_commit` to its immutable Git tree object ID.
pub fn resolve_git_tree_oid(
    worktree: &Path,
    tree_or_commit: &str,
) -> std::result::Result<String, crate::errors::AcddError> {
    use crate::errors::{AcddError, ErrorCode};
    let trimmed = tree_or_commit.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return Err(AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid tree/commit reference '{tree_or_commit}'"),
        ));
    }
    let tree_spec = format!("{trimmed}^{{tree}}");
    let oid = run_git_stdout(
        worktree,
        &["rev-parse", "--verify", &tree_spec],
        None,
        &[],
        None,
    )
    .map_err(|err| AcddError::new(ErrorCode::ExternalGitDrift, err.to_string()))?;
    Ok(oid.trim().to_owned())
}

/// List blob entries (`mode`, `oid`, `raw_path`) under multiple `dir_rels` in `tree_or_commit` in one Git call.
pub fn list_git_tree_entries_multi(
    worktree: &Path,
    tree_or_commit: &str,
    dir_rels: &[&str],
) -> std::result::Result<Vec<GitTreeEntry>, crate::errors::AcddError> {
    use crate::errors::{AcddError, ErrorCode};
    let trimmed = tree_or_commit.trim();
    let mut dir_prefixes = Vec::with_capacity(dir_rels.len());
    let mut full_tree = dir_rels.is_empty();
    for &dir_rel in dir_rels {
        if dir_rel.is_empty() || dir_rel == "." {
            full_tree = true;
            continue;
        }
        let stripped = dir_rel
            .strip_prefix("./")
            .unwrap_or(dir_rel)
            .trim_end_matches('/');
        if stripped.is_empty()
            || stripped
                .split('/')
                .any(|s| s.is_empty() || s == "." || s == ".." || s.contains('\\'))
        {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("invalid repository-relative directory '{dir_rel}'"),
            ));
        }
        dir_prefixes.push(format!("{stripped}/"));
    }
    let is_hex_oid =
        GitOid::new(trimmed).is_ok() || GitOid::new(trimmed.to_ascii_lowercase()).is_ok();
    if !is_hex_oid {
        resolve_git_tree_oid(worktree, tree_or_commit)?;
    }
    let mut args = vec!["ls-tree", "-r", "-z", "--full-tree", trimmed];
    if !full_tree {
        args.push("--");
        args.extend(dir_prefixes.iter().map(String::as_str));
    }
    let out = run_git_raw(worktree, &args, None, &[], None)
        .map_err(|err| AcddError::new(ErrorCode::ExternalGitDrift, err.to_string()))?;
    if !out.status.success() {
        return Err(AcddError::new(
            ErrorCode::ExternalGitDrift,
            format_git_failure(&args, worktree, &out),
        ));
    }
    let mut entries = Vec::new();
    for record in out.stdout.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        let Some((mode, kind, oid, raw_path)) = parse_ls_tree_z_record(record) else {
            continue;
        };
        if kind != "blob" {
            continue;
        }
        entries.push(GitTreeEntry {
            mode,
            oid,
            raw_path: raw_path.to_vec(),
        });
    }
    entries.sort_by(|a, b| a.raw_path.cmp(&b.raw_path));
    entries.dedup_by(|a, b| a.raw_path == b.raw_path);
    Ok(entries)
}
