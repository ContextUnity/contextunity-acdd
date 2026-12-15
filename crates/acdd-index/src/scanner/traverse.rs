//! Canonical construction of `ignore`-crate workspace walks and gitignore-syntax matchers
//! (`INV-CANONICAL-WALK-OWNER`). Every other module walks or matches through this owner.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use acdd_core::path_policy::{glob_matches, should_skip_walk_dir};
use anyhow::Result;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use ignore::{DirEntry, Walk, WalkBuilder};

/// Per-walk choices layered over the shared policy: symlinks are never followed and
/// `.gitignore`, `.ignore`, global and exclude files are always honored.
#[derive(Debug, Clone, Copy, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent ignore::WalkBuilder switches"
)]
pub struct WalkOptions {
    /// Skip dot-prefixed entries.
    pub skip_hidden: bool,
    /// Apply ignore files only inside a Git repository.
    pub ignore_requires_git: bool,
    /// Do not descend across filesystem boundaries.
    pub same_file_system: bool,
    /// Yield siblings ordered by file name.
    pub sort_by_name: bool,
    /// Maximum directory depth below the walk root (`None` is unbounded).
    pub max_depth: Option<usize>,
    /// Prune every `.acdd` directory below the walk root (docs check only).
    pub prune_acdd_dirs: bool,
}

/// Yields the regular (non-symlink) files under `root` in walk order, skipping unreadable entries;
/// `keep_name` returning `false` prunes an entry and its subtree by file name.
pub fn workspace_files(
    root: &Path,
    options: WalkOptions,
    keep_name: impl Fn(&OsStr) -> bool + Send + Sync + 'static,
) -> impl Iterator<Item = PathBuf> {
    regular_files(workspace_walk(root, options, move |entry| {
        keep_name(entry.file_name())
    }))
    .filter_map(Result::ok)
}

/// Yields the regular files under `root` that `.gitignore` and the shared directory skip policy
/// (`should_skip_walk_dir` plus workspace-relative path globs over the adapter's `ignored_names`)
/// leave in the walk, skipping unreadable entries.
pub fn workspace_files_ignoring(
    root: &Path,
    options: WalkOptions,
    ignored_names: BTreeSet<String>,
) -> impl Iterator<Item = PathBuf> {
    nested_files_ignoring(root, root, options, ignored_names)
}

/// Like [`workspace_files_ignoring`] for a `root` at or below `workspace`, matching the
/// `ignored_names` path globs against `workspace`-relative paths.
pub fn nested_files_ignoring(
    workspace: &Path,
    root: &Path,
    options: WalkOptions,
    ignored_names: BTreeSet<String>,
) -> impl Iterator<Item = PathBuf> {
    files_ignoring(workspace, root, options, ignored_names).filter_map(Result::ok)
}

/// Like [`workspace_files_ignoring`], but yields traversal errors (for example an unreadable
/// directory that the skip policy does not prune) instead of dropping them.
pub fn try_workspace_files_ignoring(
    root: &Path,
    options: WalkOptions,
    ignored_names: BTreeSet<String>,
) -> impl Iterator<Item = Result<PathBuf, ignore::Error>> {
    files_ignoring(root, root, options, ignored_names)
}

fn files_ignoring(
    workspace: &Path,
    root: &Path,
    options: WalkOptions,
    ignored_names: BTreeSet<String>,
) -> impl Iterator<Item = Result<PathBuf, ignore::Error>> {
    let base = workspace.to_path_buf();
    regular_files(workspace_walk(root, options, move |entry| {
        !skips_entry(entry, &base, &ignored_names)
            && !(options.prune_acdd_dirs && entry.depth() > 0 && entry.file_name() == ".acdd")
    }))
}

fn regular_files(walk: Walk) -> impl Iterator<Item = Result<PathBuf, ignore::Error>> {
    walk.filter_map(|entry| match entry {
        Ok(entry) => entry
            .file_type()
            .is_some_and(|kind| kind.is_file())
            .then(|| Ok(entry.into_path())),
        Err(error) => Some(Err(error)),
    })
}

/// Returns `true` when the shared walk skip policy prunes `entry` (never the walk root):
/// `should_skip_walk_dir` names plus `ignored_names` path globs matched relative to `base`.
pub(super) fn skips_entry(entry: &DirEntry, base: &Path, ignored_names: &BTreeSet<String>) -> bool {
    entry.depth() > 0
        && (should_skip_walk_dir(
            entry
                .path()
                .parent()
                .and_then(Path::file_name)
                .and_then(OsStr::to_str),
            &entry.file_name().to_string_lossy(),
            ignored_names,
        ) || ignored_names.iter().any(|pattern| is_path_glob(pattern)) && {
            let rel = entry.path().strip_prefix(base).unwrap_or(entry.path());
            matches_ignored_glob(&rel.to_string_lossy().replace('\\', "/"), ignored_names)
        })
}

/// Workspace-relative twin of the walk skip policy for a path the walk did not visit: `true` when
/// an ancestor directory is skipped by `should_skip_walk_dir`, or `rel` or an ancestor matches an
/// `ignored_names` path glob.
pub fn skips_rel_path(rel: &str, ignored_names: &BTreeSet<String>) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    let dirs = &parts[..parts.len() - 1];
    dirs.iter().enumerate().any(|(depth, name)| {
        should_skip_walk_dir(depth.checked_sub(1).map(|up| dirs[up]), name, ignored_names)
    }) || rel
        .match_indices('/')
        .map(|(end, _)| &rel[..end])
        .chain([rel])
        .any(|prefix| matches_ignored_glob(prefix, ignored_names))
}

fn is_path_glob(pattern: &str) -> bool {
    pattern.contains(['/', '*', '?', '{'])
}

fn matches_ignored_glob(rel: &str, ignored_names: &BTreeSet<String>) -> bool {
    ignored_names
        .iter()
        .any(|pattern| is_path_glob(pattern) && glob_matches(pattern, rel))
}

/// Builds a workspace walk over `root`; `keep` returning `false` prunes an entry and its subtree.
pub(super) fn workspace_walk(
    root: &Path,
    options: WalkOptions,
    keep: impl Fn(&DirEntry) -> bool + Send + Sync + 'static,
) -> Walk {
    let mut builder = WalkBuilder::new(root);
    builder
        .standard_filters(true)
        .hidden(options.skip_hidden)
        .require_git(options.ignore_requires_git)
        .same_file_system(options.same_file_system)
        .follow_links(false)
        .max_depth(options.max_depth)
        .filter_entry(keep);
    if options.sort_by_name {
        builder.sort_by_file_name(|a, b| a.cmp(b));
    }
    builder.build()
}

/// Compiled gitignore-syntax patterns matched against workspace-relative paths.
pub struct PathPatterns {
    matcher: Gitignore,
}

impl PathPatterns {
    /// Compiles gitignore `lines` (adapter `sensitive` policy) with the requested case semantics.
    pub fn gitignore(lines: &[String], case_insensitive: bool) -> Result<Self> {
        let mut builder = GitignoreBuilder::new("");
        builder.case_insensitive(case_insensitive)?;
        for line in lines {
            builder.add_line(None, line)?;
        }
        Ok(Self {
            matcher: builder.build()?,
        })
    }

    /// Compiles one search glob, rejecting unclosed character classes.
    pub fn glob(pattern: &str) -> Result<Self> {
        let mut builder = GitignoreBuilder::new("");
        builder.allow_unclosed_class(false);
        builder.add_line(None, pattern)?;
        Ok(Self {
            matcher: builder.build()?,
        })
    }

    /// Returns `true` when the file `rel_path` itself matches.
    pub fn matches(&self, rel_path: &str) -> bool {
        self.matcher.matched(rel_path, false).is_ignore()
    }

    /// Returns `true` when `rel_path` or any parent directory matches.
    pub fn matches_path_or_parents(&self, rel_path: &str) -> bool {
        self.matcher
            .matched_path_or_any_parents(rel_path, false)
            .is_ignore()
    }
}
