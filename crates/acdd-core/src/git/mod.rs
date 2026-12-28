//! Git execution and repository/worktree root resolution helpers.

mod blobs;
mod error;
mod exec;
mod history;
mod repo;
mod worktree;

pub use blobs::{
    diff_worktree_file_against_rev, git_object_ids_at_paths_batch, git_paths_clean_against_head,
    materialize_git_tree, read_git_blob_utf8, read_git_blobs_at_paths_batch,
    read_git_blobs_utf8_batch,
};
pub use error::GitError;
pub use exec::{format_git_failure, git_command, git_stdout, run_git_raw, scrub_git_env};
pub use history::{
    collect_bounded_log_name_status, git_diff_name_status, list_git_tree_entries_multi,
    parse_ls_tree_z_record, resolve_git_commit, resolve_git_tree_oid, resolve_git_tree_or_commit,
    GitLogCommit, GitLogSnapshot, GitTreeEntry,
};
pub use repo::{ensure_git_repo, git_commits_in_head_ancestry, git_head_oid};
pub use worktree::GitWorktree;

use crate::contracts::ids::GitOid;
use error::Result;
use repo::{bytes_to_path_exact, git_rev_parse_path_exact, strip_line_ending};
use std::path::{Path, PathBuf};

impl GitWorktree {
    /// Lists owned worktrees together with their HEAD commit OID and checked-out local branch.
    pub fn list_owned_worktrees_info(&self) -> Result<Vec<OwnedWorktreeInfo>> {
        list_owned_worktrees_info(&self.root)
    }
}

fn is_real_git_dir(root: &Path) -> bool {
    std::fs::symlink_metadata(root.join(".git"))
        .is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_dir())
}

/// Resolves the repository common `.git` directory via `git rev-parse --path-format=absolute --git-common-dir`
/// without trimming whitespace from path segments.
pub fn git_common_dir(worktree: &Path) -> Result<PathBuf> {
    git_rev_parse_path_exact(worktree, "--git-common-dir")
}

/// Canonical path, HEAD commit OID, and checked-out local branch for an owned Git worktree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnedWorktreeInfo {
    pub path: PathBuf,
    pub head: Option<String>,
    pub branch: Option<String>,
}

/// Lists all existing canonical worktree roots owned by the repository at `root`,
/// preserving exact trailing whitespace and rejecting stale or foreign directories.
pub fn list_owned_worktrees(root: &Path) -> Result<Vec<PathBuf>> {
    Ok(list_owned_worktrees_info(root)?
        .into_iter()
        .map(|info| info.path)
        .collect())
}

fn verify_owned_worktree_registration(
    canon_p: &Path,
    expected_common: &Path,
    verified_primary: Option<&Path>,
    root: &Path,
    porcelain_branch: Option<&str>,
) -> bool {
    if canon_p != root
        && (git_rev_parse_path_exact(canon_p, "--show-toplevel") // allow-discard: failed toplevel probe fails closed to false
            .ok()
            .as_deref()
            != Some(canon_p)
            // allow-discard: failed common-dir probe fails closed to false
            || git_common_dir(canon_p).ok().as_deref() != Some(expected_common))
    {
        return false;
    }
    let Ok(actual_git_dir) = git_rev_parse_path_exact(canon_p, "--git-dir") else {
        return false;
    };
    if actual_git_dir == expected_common {
        if !is_real_git_dir(canon_p) || verified_primary != Some(canon_p) {
            return false;
        }
    } else if !verify_linked_gitdir_backlink(canon_p, &actual_git_dir) {
        return false;
    }
    verify_live_head_branch(canon_p, porcelain_branch)
}

fn verify_linked_gitdir_backlink(canon_p: &Path, actual_git_dir: &Path) -> bool {
    if !std::fs::symlink_metadata(canon_p.join(".git"))
        .is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_file())
    {
        return false;
    }
    let Ok(raw_gitdir) = std::fs::read(actual_git_dir.join("gitdir")) else {
        return false;
    };
    let Ok(gitdir_path) = bytes_to_path_exact(strip_line_ending(&raw_gitdir)) else {
        return false;
    };
    let resolved = if gitdir_path.is_absolute() {
        gitdir_path
    } else {
        actual_git_dir.join(gitdir_path)
    };
    let Some(registered_root) = resolved.parent() else {
        return false;
    };
    // allow-discard: unresolvable registered root fails ownership verification
    crate::fs::canonicalize_path(registered_root)
        .ok()
        .as_deref()
        == Some(canon_p)
}

fn verify_live_head_branch(canon_p: &Path, porcelain_branch: Option<&str>) -> bool {
    let Ok(sym_out) = git_command(canon_p, &["symbolic-ref", "--quiet", "HEAD"]) else {
        return false;
    };
    let live_branch = match sym_out.status.code() {
        Some(0) => {
            let trimmed = strip_line_ending(&sym_out.stdout);
            let Ok(ref_name) = std::str::from_utf8(trimmed) else {
                return false;
            };
            let Some(branch) = ref_name
                .strip_prefix("refs/heads/")
                .filter(|name| !name.is_empty())
            else {
                return false;
            };
            Some(branch)
        }
        Some(1) => None,
        _ => return false,
    };
    live_branch == porcelain_branch
}

/// Lists owned worktrees together with the commit OID and local branch reported by Git.
pub fn list_owned_worktrees_info(root: &Path) -> Result<Vec<OwnedWorktreeInfo>> {
    let expected_common = git_common_dir(root)?;
    let verified_primary = (is_real_git_dir(root)
        || expected_common.file_name() == Some(std::ffi::OsStr::new(".git")))
    .then(|| primary_worktree_root(root))
    .flatten();
    let output = git_command(root, &["worktree", "list", "--porcelain", "-z"])?;
    if !output.status.success() {
        return Err(GitError::msg(format!(
            "ACDD_GIT_ERROR: {}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    let mut records = output.stdout.split(|b| *b == 0).peekable();
    while let Some(rec) = records.next() {
        let Some(raw_bytes) = rec.strip_prefix(b"worktree ") else {
            continue;
        };
        let (head, branch) = parse_worktree_porcelain_attrs(&mut records);
        let Ok(p) = bytes_to_path_exact(raw_bytes) else {
            continue;
        };
        if std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_symlink()) || !p.is_dir() {
            continue;
        }
        let Ok(canon_p) = crate::fs::canonicalize_path(&p) else {
            continue;
        };
        if !verify_owned_worktree_registration(
            &canon_p,
            &expected_common,
            verified_primary.as_deref(),
            root,
            branch.as_deref(),
        ) {
            continue;
        }
        if seen.insert(canon_p.clone()) {
            out.push(OwnedWorktreeInfo {
                path: canon_p,
                head,
                branch,
            });
        }
    }
    Ok(out)
}

fn parse_worktree_porcelain_attrs<'a>(
    records: &mut std::iter::Peekable<impl Iterator<Item = &'a [u8]>>,
) -> (Option<String>, Option<String>) {
    let mut head = None;
    let mut branch = None;
    while let Some(attr) = records.peek() {
        if attr.is_empty() || attr.starts_with(b"worktree ") {
            break;
        }
        let attr = records.next().expect("peeked attribute");
        if let Some(oid_bytes) = attr.strip_prefix(b"HEAD ") {
            head = std::str::from_utf8(oid_bytes)
                .ok()
                .and_then(|oid| GitOid::new(oid).ok())
                .filter(|oid| !oid.as_str().bytes().all(|b| b == b'0'))
                .map(|oid| oid.as_str().to_owned());
        } else if let Some(ref_bytes) = attr.strip_prefix(b"branch refs/heads/") {
            branch = std::str::from_utf8(ref_bytes)
                .ok()
                .filter(|name| !name.is_empty())
                .map(str::to_owned);
        }
    }
    (head, branch)
}

/// Reads a regular-file `.git` pointer (`gitdir:`) without following symlinks.
fn read_gitdir_pointer(root: &Path) -> Option<PathBuf> {
    let dot_git = root.join(".git");
    if !std::fs::symlink_metadata(&dot_git)
        .is_ok_and(|m| !m.file_type().is_symlink() && m.file_type().is_file())
    {
        return None;
    }
    let pointer = std::fs::read_to_string(&dot_git).ok()?;
    let gitdir = Path::new(pointer.lines().next()?.strip_prefix("gitdir:")?.trim());
    Some(root.join(gitdir))
}

/// Common Git directory behind a `.git` pointer file (`gitdir:`), without spawning Git: the gitdir's `commondir`
/// target for a linked worktree, or `<root>/.git` (so `root` is the primary checkout) for a `--separate-git-dir`
/// checkout whose gitdir has no `commondir`; `None` when the pointer is absent or malformed.
fn linked_common_dir(root: &Path) -> Option<PathBuf> {
    let gitdir = read_gitdir_pointer(root)?;
    let Ok(common) = std::fs::read_to_string(gitdir.join("commondir")) else {
        return gitdir.is_dir().then(|| root.join(".git"));
    };
    // allow-discard: missing or malformed commondir returns None
    crate::fs::canonicalize_path(&gitdir.join(common.trim_end_matches(['\r', '\n']))).ok()
}

/// Returns `true` when `root` is a primary Git checkout (real `.git` directory or a
/// `--separate-git-dir` pointer whose target has no `commondir`), and `false` for linked
/// worktrees, bare common directories, symlinks, or malformed `.git` pointers.
fn is_primary_checkout(root: &Path) -> bool {
    is_real_git_dir(root)
        || read_gitdir_pointer(root)
            .is_some_and(|gitdir| gitdir.is_dir() && !gitdir.join("commondir").exists())
}

/// Resolves the primary worktree root for a repository or linked worktree.
pub fn primary_worktree_root(root: &Path) -> Option<PathBuf> {
    if is_real_git_dir(root) {
        // allow-discard: unresolvable git root returns None
        return crate::fs::canonicalize_path(root).ok();
    }
    if !root.join(".git").exists() {
        return None;
    }
    // allow-discard: non-git or unreadable repo returns None
    if let Some(common_dir) = linked_common_dir(root).or_else(|| git_common_dir(root).ok()) {
        if common_dir.file_name() == Some(std::ffi::OsStr::new(".git")) {
            if let Some(parent) = common_dir.parent().filter(|p| p.is_dir()) {
                return Some(
                    // allow-discard: fall back to raw parent dir if canonicalization fails
                    crate::fs::canonicalize_path(parent).unwrap_or_else(|_| parent.to_path_buf()),
                );
            }
        }
        return list_owned_worktrees(root) // allow-discard: fall back to common_dir when worktree list is unavailable
            .ok()
            .and_then(|v| v.into_iter().find(|p| is_primary_checkout(p)))
            .or(Some(common_dir));
    }
    None
}

type PathSet = std::collections::BTreeSet<String>;
const LS_IGNORED: &str = "ls-files --others --ignored --exclude-standard -z";
const CHECK_IGNORE: &str = "check-ignore --stdin -z --no-index";

/// Collect gitignored untracked workspace-relative paths under `root` (empty outside Git repos).
pub fn collect_gitignored_untracked_files(root: &Path) -> PathSet {
    git_rel_paths(root, LS_IGNORED, None)
}

/// Gitignored paths under `root` (ignored directories as one entry; empty outside Git repos).
pub fn collect_gitignored_paths(root: &Path) -> PathSet {
    git_rel_paths(root, &format!("{LS_IGNORED} --directory"), None)
}

/// Subset of `dirs` Git ignores (itself or an ancestor): one batched `check-ignore --no-index`, immune to tracked files inside.
pub fn filter_gitignored_dirs(root: &Path, dirs: &[String]) -> PathSet {
    let stdin = dirs.iter().map(|d| format!("{d}/\0")).collect::<String>();
    git_rel_paths(root, CHECK_IGNORE, Some(stdin.as_bytes()))
}

fn git_rel_paths(root: &Path, args: &str, stdin: Option<&[u8]>) -> PathSet {
    let args: Vec<&str> = args.split(' ').collect();
    let out = run_git_raw(root, &args, None, &[], stdin).ok(); // allow-discard: documented empty set outside Git repos
    let stdout = out.filter(|o| o.status.success()).map(|o| o.stdout);
    let entries = stdout.iter().flat_map(|s| s.split(|&b| b == 0));
    entries
        .filter_map(|e| std::str::from_utf8(e).ok())
        .filter_map(crate::path_policy::normalize_rel_path)
        .collect()
}
