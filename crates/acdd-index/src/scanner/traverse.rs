//! Canonical construction of `ignore`-crate workspace walks and gitignore-syntax matchers
//! (`INV-CANONICAL-WALK-OWNER`). Every other module walks or matches through this owner.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use anyhow::Result;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use ignore::{DirEntry, Walk, WalkBuilder};

/// Per-walk choices layered over the shared policy: symlinks are never followed and
/// `.gitignore`, `.ignore`, global and exclude files are always honored.
#[derive(Debug, Clone, Copy, Default)]
pub struct WalkOptions {
    /// Skip dot-prefixed entries.
    pub skip_hidden: bool,
    /// Apply ignore files only inside a Git repository.
    pub ignore_requires_git: bool,
    /// Do not descend across filesystem boundaries.
    pub same_file_system: bool,
    /// Yield siblings ordered by file name.
    pub sort_by_name: bool,
}

/// Yields the regular (non-symlink) files under `root` in walk order, skipping unreadable entries;
/// `keep_name` returning `false` prunes an entry and its subtree by file name.
pub fn workspace_files(
    root: &Path,
    options: WalkOptions,
    keep_name: impl Fn(&OsStr) -> bool + Send + Sync + 'static,
) -> impl Iterator<Item = PathBuf> {
    workspace_walk(root, options, move |entry| keep_name(entry.file_name()))
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_some_and(|kind| kind.is_file()))
        .map(DirEntry::into_path)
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
