//! Lightweight typed facade over Git worktree operations.

use super::error::{GitError, Result};
use super::exec::{format_git_failure, run_git_bounded_with_token, GitExecOpts};
use super::history::{resolve_git_commit, resolve_git_tree_oid};
use super::repo::{git_head_oid, validate_git_rev};
use crate::contracts::ids::{CommitOid, TreeOid};
use std::path::{Path, PathBuf};

/// Rename-detection policy for Git diffs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenamePolicy {
    /// Detect renames (`-M`).
    Detect,
    /// Treat renames as delete + add (`--no-renames`).
    NoRenames,
}

/// Commit metadata returned by [`GitWorktree::commits_batch`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitCommitInfo {
    /// Full commit OID.
    pub oid: CommitOid,
    /// Root tree OID of the commit.
    pub tree: TreeOid,
    /// Raw commit message body (`%B`).
    pub body: String,
}

/// Typed handle for Git repository/worktree operations rooted at a specific path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitWorktree {
    pub(super) root: PathBuf,
}

impl GitWorktree {
    /// Creates a handle for the Git worktree at `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Resolves `HEAD` to a validated commit OID, returning `Ok(None)` for an unborn `HEAD`.
    pub fn head_oid(&self) -> Result<Option<CommitOid>> {
        git_head_oid(&self.root)?
            .map(|oid| CommitOid::new(oid).map_err(|e| GitError::msg(e.to_string())))
            .transpose()
    }

    /// Validates and resolves `rev` to a [`CommitOid`] inside this worktree.
    pub fn resolve_commit(&self, rev: &str) -> Result<CommitOid> {
        let oid = resolve_git_commit(&self.root, rev)?;
        CommitOid::new(oid).map_err(|e| GitError::msg(e.to_string()))
    }

    /// Validates and resolves `rev` to a [`TreeOid`] inside this worktree.
    pub fn resolve_tree(&self, rev: &str) -> Result<TreeOid> {
        let oid =
            resolve_git_tree_oid(&self.root, rev).map_err(|e| GitError::msg(e.to_string()))?;
        TreeOid::new(oid).map_err(|e| GitError::msg(e.to_string()))
    }

    /// Returns `true` when the working tree has no staged, unstaged, or untracked changes.
    pub fn is_clean(&self) -> Result<bool> {
        let args = ["status", "--porcelain", "-z"];
        let output = run_git_bounded_with_token(
            &self.root,
            &args,
            GitExecOpts {
                read_only: true,
                ..GitExecOpts::default()
            },
        )?;
        if !output.status.success() {
            return Err(GitError::msg(format_git_failure(
                &args, &self.root, &output,
            )));
        }
        Ok(output.stdout.is_empty())
    }

    /// Runs `git diff-tree <flags...> -z <base> <new>` and returns raw NUL-delimited stdout bytes.
    pub fn diff_z(&self, base: &str, new: &str, flags: &[&str]) -> Result<Vec<u8>> {
        let base = validate_git_rev(base)?;
        let new = validate_git_rev(new)?;
        let mut args = Vec::with_capacity(flags.len() + 5);
        args.push("diff-tree");
        args.extend_from_slice(flags);
        args.push("-z");
        args.push("--end-of-options");
        args.push(base);
        args.push(new);
        let output = run_git_bounded_with_token(
            &self.root,
            &args,
            GitExecOpts {
                read_only: true,
                ..GitExecOpts::default()
            },
        )?;
        if !output.status.success() {
            return Err(GitError::msg(format_git_failure(
                &args, &self.root, &output,
            )));
        }
        Ok(output.stdout)
    }

    /// Runs `git -c core.quotePath=false -c diff.noprefix=false diff --no-ext-diff -z --numstat`
    /// between `from` and `to` with explicit [`RenamePolicy`] and optional alternate object dir.
    pub fn diff_numstat(
        &self,
        from: &str,
        to: &str,
        rename: RenamePolicy,
        alt_object_dir: Option<&str>,
    ) -> Result<Vec<u8>> {
        self.diff_formatted(from, to, rename, "--numstat", alt_object_dir)
    }

    /// Runs `git -c core.quotePath=false -c diff.noprefix=false diff --no-ext-diff -z -U<context_lines>`
    /// between `from` and `to` with explicit [`RenamePolicy`] and optional alternate object dir.
    pub fn diff_hunks(
        &self,
        from: &str,
        to: &str,
        rename: RenamePolicy,
        context_lines: usize,
        alt_object_dir: Option<&str>,
    ) -> Result<Vec<u8>> {
        let unified = format!("-U{context_lines}");
        self.diff_formatted(from, to, rename, &unified, alt_object_dir)
    }

    fn diff_formatted(
        &self,
        from: &str,
        to: &str,
        rename: RenamePolicy,
        format_flag: &str,
        alt_object_dir: Option<&str>,
    ) -> Result<Vec<u8>> {
        let from = validate_git_rev(from)?;
        let to = validate_git_rev(to)?;
        let rename_flag = match rename {
            RenamePolicy::Detect => "-M",
            RenamePolicy::NoRenames => "--no-renames",
        };
        let args = [
            "-c",
            "core.quotePath=false",
            "-c",
            "diff.noprefix=false",
            "diff",
            "--no-ext-diff",
            rename_flag,
            "-z",
            format_flag,
            "--end-of-options",
            from,
            to,
        ];
        let env: Vec<(&str, &str)> = alt_object_dir
            .map(|dir| ("GIT_ALTERNATE_OBJECT_DIRECTORIES", dir))
            .into_iter()
            .collect();
        let output = run_git_bounded_with_token(
            &self.root,
            &args,
            GitExecOpts {
                extra_env: &env,
                read_only: true,
                ..GitExecOpts::default()
            },
        )?;
        if !output.status.success() {
            return Err(GitError::msg(format_git_failure(
                &args, &self.root, &output,
            )));
        }
        Ok(output.stdout)
    }

    /// Reads `(oid, tree, body)` for `oids` in input order using one `git log --no-walk --stdin` call.
    pub fn commits_batch(&self, oids: &[&CommitOid]) -> Result<Vec<GitCommitInfo>> {
        if oids.is_empty() {
            return Ok(Vec::new());
        }
        let mut stdin = String::with_capacity(oids.len() * 65);
        for oid in oids {
            stdin.push_str(oid.as_str());
            stdin.push('\n');
        }
        let args = [
            "-c",
            "log.showSignature=false",
            "log",
            "--no-show-signature",
            "--no-walk=unsorted",
            "--stdin",
            "-z",
            "--format=%H%x00%T%x00%B",
        ];
        let output = run_git_bounded_with_token(
            &self.root,
            &args,
            GitExecOpts {
                stdin_bytes: Some(stdin.as_bytes()),
                read_only: true,
                ..GitExecOpts::default()
            },
        )?;
        if !output.status.success() {
            return Err(GitError::msg(format_git_failure(
                &args, &self.root, &output,
            )));
        }
        let mut commits = Vec::with_capacity(oids.len());
        let mut fields = output.stdout.split(|&b| b == 0);
        while let Some(oid_raw) = fields.next() {
            if oid_raw.is_empty() && commits.len() == oids.len() {
                break;
            }
            let tree_raw = fields
                .next()
                .ok_or_else(|| GitError::msg("missing tree oid in commits_batch"))?;
            let body_raw = fields
                .next()
                .ok_or_else(|| GitError::msg("missing commit body in commits_batch"))?;
            let oid = CommitOid::new(String::from_utf8_lossy(oid_raw).trim())
                .map_err(|e| GitError::msg(e.to_string()))?;
            let tree = TreeOid::new(String::from_utf8_lossy(tree_raw).trim())
                .map_err(|e| GitError::msg(e.to_string()))?;
            let body = String::from_utf8_lossy(body_raw).into_owned();
            commits.push(GitCommitInfo { oid, tree, body });
        }
        if commits.len() != oids.len() {
            return Err(GitError::msg(format!(
                "commits_batch returned {} commit(s), expected {}",
                commits.len(),
                oids.len()
            )));
        }
        Ok(commits)
    }
}

/// Returns true when every repository-relative path has no staged, unstaged, or untracked changes.
pub fn git_paths_clean_against_head(worktree: &Path, paths: &[&str]) -> Result<bool> {
    if paths.is_empty() {
        return Ok(true);
    }
    let norm: Vec<String> = paths
        .iter()
        .map(|p| {
            crate::path_policy::normalize_rel_path(p)
                .ok_or_else(|| GitError::msg("invalid relative Git path"))
        })
        .collect::<Result<_>>()?;
    let mut args = vec![
        "status",
        "--porcelain",
        "-z",
        "--untracked-files=normal",
        "--",
    ];
    args.extend(norm.iter().map(String::as_str));
    let out = run_git_bounded_with_token(
        worktree,
        &args,
        GitExecOpts {
            read_only: true,
            ..GitExecOpts::default()
        },
    )?;
    Ok(out.status.success() && out.stdout.is_empty())
}
