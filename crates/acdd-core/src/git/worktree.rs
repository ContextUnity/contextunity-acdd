//! Lightweight typed facade over Git worktree operations.

use super::error::{GitError, Result};
use super::exec::{format_git_failure, run_git_raw};
use super::history::{resolve_git_commit, resolve_git_tree_oid};
use super::repo::git_head_oid;
use crate::contracts::ids::{CommitOid, TreeOid};
use std::path::PathBuf;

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

    /// Runs `git diff-tree <flags...> -z <base> <new>` and returns raw NUL-delimited stdout bytes.
    pub fn diff_z(&self, base: &str, new: &str, flags: &[&str]) -> Result<Vec<u8>> {
        let mut args = Vec::with_capacity(flags.len() + 4);
        args.push("diff-tree");
        args.extend_from_slice(flags);
        args.push("-z");
        args.push(base);
        args.push(new);
        let output = run_git_raw(&self.root, &args, None, &[], None)?;
        if !output.status.success() {
            return Err(GitError::msg(format_git_failure(
                &args, &self.root, &output,
            )));
        }
        Ok(output.stdout)
    }
}
