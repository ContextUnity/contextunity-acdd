//! Canonical pure-Rust construction of `ignore`-crate workspace walks, gitignore-syntax matchers,
//! and sensitive-path policy checks (`INV-CANONICAL-WALK-OWNER`, `INV-CORE-PURE-FS-SEAMS`).

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::config;
use crate::fs::path_primitives::path_error;
use crate::path_policy::{
    normalize_rel_path, should_skip_walk_dir, CompiledGlob, CompiledGlobSet,
    BUILTIN_SENSITIVE_PATTERNS,
};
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
    files_ignoring(workspace, root, options, ignored_names, None).filter_map(Result::ok)
}

/// Like [`nested_files_ignoring`], pruning subdirectories during descent whenever
/// `include_globs.matches_dir_prefix` returns `false`.
pub fn nested_files_ignoring_for_globs(
    workspace: &Path,
    root: &Path,
    options: WalkOptions,
    ignored_names: BTreeSet<String>,
    include_globs: CompiledGlobSet,
) -> impl Iterator<Item = PathBuf> {
    files_ignoring(workspace, root, options, ignored_names, Some(include_globs))
        .filter_map(Result::ok)
}

/// Like [`workspace_files_ignoring`], but yields traversal errors (for example an unreadable
/// directory that the skip policy does not prune) instead of dropping them.
pub(crate) fn try_workspace_files_ignoring(
    root: &Path,
    options: WalkOptions,
    ignored_names: BTreeSet<String>,
) -> impl Iterator<Item = Result<PathBuf, ignore::Error>> {
    files_ignoring(root, root, options, ignored_names, None)
}

fn files_ignoring(
    workspace: &Path,
    root: &Path,
    options: WalkOptions,
    ignored_names: BTreeSet<String>,
    include_globs: Option<CompiledGlobSet>,
) -> impl Iterator<Item = Result<PathBuf, ignore::Error>> {
    let base = workspace.to_path_buf();
    let compiled = CompiledWalkIgnore::new(ignored_names);
    regular_files(workspace_walk(root, options, move |entry| {
        if compiled.skips_entry(entry, &base)
            || (options.prune_acdd_dirs && entry.depth() > 0 && entry.file_name() == ".acdd")
        {
            return false;
        }
        let Some(globs) = include_globs.as_ref() else {
            return true;
        };
        if entry.depth() == 0 || !entry.file_type().is_some_and(|kind| kind.is_dir()) {
            return true;
        }
        let rel = entry.path().strip_prefix(&base).unwrap_or(entry.path());
        globs.matches_dir_prefix(&rel.to_string_lossy().replace('\\', "/"))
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

/// Precompiled walk skip matcher combining `should_skip_walk_dir` names with
/// workspace-relative path globs from `ignored_names` compiled once per walk.
#[derive(Debug, Clone)]
pub struct CompiledWalkIgnore {
    ignored_names: BTreeSet<String>,
    path_globs: Vec<CompiledGlob>,
}

impl CompiledWalkIgnore {
    /// Compiles `ignored_names` into reusable directory-name and path-glob matchers.
    pub fn new(ignored_names: BTreeSet<String>) -> Self {
        let path_globs = compile_path_globs(&ignored_names);
        Self {
            ignored_names,
            path_globs,
        }
    }

    /// Returns the configured ignored names backing this matcher.
    pub fn ignored_names(&self) -> &BTreeSet<String> {
        &self.ignored_names
    }

    /// Returns `true` when the shared walk skip policy prunes `entry` (never the walk root).
    pub fn skips_entry(&self, entry: &DirEntry, base: &Path) -> bool {
        entry.depth() > 0
            && (should_skip_walk_dir(
                entry
                    .path()
                    .parent()
                    .and_then(Path::file_name)
                    .and_then(OsStr::to_str),
                &entry.file_name().to_string_lossy(),
                &self.ignored_names,
            ) || (!self.path_globs.is_empty() && {
                let rel = entry.path().strip_prefix(base).unwrap_or(entry.path());
                matches_compiled_globs(&rel.to_string_lossy().replace('\\', "/"), &self.path_globs)
            }))
    }

    /// Workspace-relative twin of [`Self::skips_entry`] for a path the walk did not visit: `true`
    /// when an ancestor directory is skipped by `should_skip_walk_dir`, or `rel` or an ancestor
    /// matches a precompiled `ignored_names` path glob.
    pub fn skips_rel_path(&self, rel: &str) -> bool {
        let parts: Vec<&str> = rel.split('/').collect();
        let dirs = &parts[..parts.len() - 1];
        if dirs.iter().enumerate().any(|(depth, name)| {
            should_skip_walk_dir(
                depth.checked_sub(1).map(|up| dirs[up]),
                name,
                &self.ignored_names,
            )
        }) {
            return true;
        }
        !self.path_globs.is_empty()
            && rel
                .match_indices('/')
                .map(|(end, _)| &rel[..end])
                .chain([rel])
                .any(|prefix| matches_compiled_globs(prefix, &self.path_globs))
    }
}

fn compile_path_globs(ignored_names: &BTreeSet<String>) -> Vec<CompiledGlob> {
    ignored_names
        .iter()
        .filter(|pattern| is_path_glob(pattern))
        .map(|pattern| CompiledGlob::new(pattern))
        .collect()
}

fn is_path_glob(pattern: &str) -> bool {
    pattern.contains(['/', '*', '?', '{'])
}

fn matches_compiled_globs(rel: &str, path_globs: &[CompiledGlob]) -> bool {
    normalize_rel_path(rel).is_some_and(|norm| {
        let segs: Vec<&str> = norm.split('/').collect();
        path_globs.iter().any(|glob| glob.matches_segments(&segs))
    })
}

/// Builds a workspace walk over `root`; `keep` returning `false` prunes an entry and its subtree.
pub fn workspace_walk(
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

/// Yields every non-directory entry under `root` (including symlinks and gitignored files)
/// without following symlinks, surfacing traversal/read errors instead of dropping them.
/// `keep_entry(depth, file_name)` returning `false` prunes that entry and its subtree.
pub fn try_all_entries_unignored(
    root: &Path,
    same_file_system: bool,
    keep_entry: impl Fn(usize, &OsStr) -> bool + Send + Sync + 'static,
) -> impl Iterator<Item = Result<PathBuf, ignore::Error>> {
    build_unignored_walk(root, same_file_system, keep_entry).filter_map(non_dir_entry)
}

fn build_unignored_walk(
    root: &Path,
    same_file_system: bool,
    keep_entry: impl Fn(usize, &OsStr) -> bool + Send + Sync + 'static,
) -> Walk {
    let mut builder = WalkBuilder::new(root);
    builder
        .standard_filters(false)
        .hidden(false)
        .follow_links(false)
        .same_file_system(same_file_system)
        .sort_by_file_name(|a, b| a.cmp(b))
        .filter_entry(move |entry| {
            entry.depth() == 0 || keep_entry(entry.depth(), entry.file_name())
        });
    builder.build()
}

fn non_dir_entry(entry: Result<DirEntry, ignore::Error>) -> Option<Result<PathBuf, ignore::Error>> {
    match entry {
        Ok(entry) if entry.depth() == 0 => None,
        Ok(entry) => {
            let is_dir = entry.file_type().is_some_and(|kind| kind.is_dir());
            (!is_dir).then(|| Ok(entry.into_path()))
        }
        Err(error) => Some(Err(error)),
    }
}

/// Compiled gitignore-syntax patterns matched against workspace-relative paths.
pub struct PathPatterns {
    matcher: Gitignore,
}

impl PathPatterns {
    /// Compiles gitignore `lines` (adapter `sensitive` policy) with the requested case semantics.
    pub fn gitignore(lines: &[String], case_insensitive: bool) -> Result<Self, ignore::Error> {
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
    pub fn glob(pattern: &str) -> Result<Self, ignore::Error> {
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
    /// Compiles the built-in sensitive denial patterns once for repeated path checks.
    pub fn builtin_sensitive(case_insensitive: bool) -> std::io::Result<Self> {
        let builtin = BUILTIN_SENSITIVE_PATTERNS.map(String::from);
        compile_sensitive_matcher(&builtin, case_insensitive)
    }

    /// Validates that a relative plain path is not matched by this pattern set or any parent.
    pub fn check_sensitive_rel(&self, path: &str) -> std::io::Result<()> {
        let rel = normalize_sensitive_rel(path)?;
        if self.matches_path_or_parents(&rel) {
            return Err(path_error("SENSITIVE_FILE: blocked by sensitive policy"));
        }
        Ok(())
    }
}

/// Validates that `path` is not blocked by built-in denials or `adapter.sensitive` under
/// `case_insensitive` matching.
///
/// `path` must be a relative plain path (`.` components, repeated and trailing separators are
/// dropped by the native path parser; filename bytes such as whitespace are preserved exactly).
/// Rooted, prefixed, or `..` spellings are refused with an ordinary path diagnostic.
pub fn check_sensitive_path_with_case(
    adapter: &config::Adapter,
    path: &str,
    case_insensitive: bool,
) -> std::io::Result<()> {
    PathPatterns::builtin_sensitive(case_insensitive)?.check_sensitive_rel(path)?;
    compile_sensitive_matcher(&adapter.sensitive, case_insensitive)?.check_sensitive_rel(path)
}

fn compile_sensitive_matcher(
    patterns: &[String],
    case_insensitive: bool,
) -> std::io::Result<PathPatterns> {
    PathPatterns::gitignore(patterns, case_insensitive).map_err(std::io::Error::other)
}

fn normalize_sensitive_rel(path: &str) -> std::io::Result<String> {
    let plain = Path::new(path);
    if !crate::fs::workspace_paths::safe_relative(plain) {
        return Err(path_error("path must be a relative plain path"));
    }
    Ok(plain
        .iter()
        .filter_map(OsStr::to_str)
        .filter(|segment| *segment != ".")
        .collect::<Vec<_>>()
        .join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path_policy::glob_matches;

    #[test]
    fn compiled_walk_ignore_matches_names_globs_and_braces() {
        let empty = CompiledWalkIgnore::new(BTreeSet::new());
        assert!(empty.path_globs.is_empty());
        assert!(!empty.skips_rel_path("manual/uk/guide.md"));

        let exact_only: BTreeSet<String> = ["generated".to_owned()].into_iter().collect();
        let exact = CompiledWalkIgnore::new(exact_only);
        assert!(exact.path_globs.is_empty());
        assert!(exact.skips_rel_path("generated/file.rs"));
        assert!(!exact.skips_rel_path("src/generated.rs"));

        let patterns = ["manual/{uk,de}/**", "**/vendor/**"];
        let ignored: BTreeSet<String> = patterns.iter().map(|p| (*p).to_owned()).collect();
        let compiled = CompiledWalkIgnore::new(ignored);
        assert_eq!(compiled.path_globs.len(), patterns.len());
        for (rel, expect) in [
            ("manual/uk/page.md", true),
            ("manual/de/nested/page.md", true),
            ("manual\\uk\\page.md", true),
            ("manual/en/page.md", false),
            ("web/vendor/lib.js", true),
            ("vendor/lib.js", true),
            ("src/app.rs", false),
        ] {
            let norm = rel.replace('\\', "/");
            let legacy = patterns.iter().any(|p| glob_matches(p, &norm));
            assert_eq!(legacy, expect, "legacy glob_matches({rel:?})");
            assert_eq!(
                matches_compiled_globs(&norm, &compiled.path_globs),
                expect,
                "matches_compiled_globs({rel:?})"
            );
            assert_eq!(
                compiled.skips_rel_path(&norm),
                expect,
                "skips_rel_path({rel:?})"
            );
        }
    }
}
