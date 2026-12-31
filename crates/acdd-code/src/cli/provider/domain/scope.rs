//! Scope expansion and git diff path helpers for `cli/provider/domain/`.

use acdd_code::scanner::{workspace_files, WalkOptions};
use acdd_core::config::Adapter;
use acdd_core::fs::confined_io::checked_child;
use acdd_core::fs::walk::PathPatterns;
use acdd_core::git::git_command;
use acdd_core::path_policy::{expand_glob_braces, normalize_rel_path, WorkspacePathPolicy};
use std::collections::BTreeSet;
use std::path::Path;

/// Canonical exposure filter combining `WorkspacePathPolicy` with built-in and adapter sensitive patterns.
pub(super) struct ExposureFilter<'a> {
    policy: &'a WorkspacePathPolicy,
    builtin_sensitive: Option<PathPatterns>,
    adapter_sensitive: Option<PathPatterns>,
}

impl<'a> ExposureFilter<'a> {
    /// Compiles exposure matchers once per lens invocation.
    pub(super) fn new(adapter: &Adapter, policy: &'a WorkspacePathPolicy) -> Self {
        let ci = cfg!(any(target_os = "macos", target_os = "windows"));
        // allow-discard: built-in sensitive list is static valid globs
        let builtin_sensitive = PathPatterns::builtin_sensitive(ci).ok();
        // allow-discard: invalid user sensitive globs already rejected at config load
        let adapter_sensitive = PathPatterns::gitignore(&adapter.sensitive, ci).ok();
        Self {
            policy,
            builtin_sensitive,
            adapter_sensitive,
        }
    }

    /// Returns `true` when `rel_path` is allowed by both `policy` and sensitive path patterns.
    pub(super) fn is_exposed(&self, rel_path: &str) -> bool {
        let Some(norm) = normalize_rel_path(rel_path) else {
            return false;
        };
        if !self.policy.is_candidate_included(&norm) {
            return false;
        }
        !self
            .builtin_sensitive
            .as_ref()
            .is_some_and(|m| m.matches_path_or_parents(&norm))
            && !self
                .adapter_sensitive
                .as_ref()
                .is_some_and(|m| m.matches_path_or_parents(&norm))
    }
}

pub(super) fn baseline_or_head(baseline_ref: Option<&str>) -> &str {
    baseline_ref
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("HEAD")
}

pub(super) fn diff_paths_filtered(
    worktree: &Path,
    policy: &WorkspacePathPolicy,
    baseline: &str,
    diff_filter: &str,
    mut keep: impl FnMut(&str) -> bool,
) -> Vec<String> {
    if baseline.starts_with('-') {
        return Vec::new();
    }
    let Ok(out) = git_command(
        worktree,
        &["diff", "--name-only", "-z", diff_filter, baseline, "--"],
    ) else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    out.stdout
        .split(|&b| b == 0)
        .filter(|b| !b.is_empty())
        .filter_map(|raw| normalize_rel_path(&String::from_utf8_lossy(raw)))
        .filter(|rel| policy.is_candidate_included(rel) && keep(rel))
        .collect()
}

pub(super) fn deleted_scoped_files(
    worktree: &Path,
    scope: &[String],
    policy: &WorkspacePathPolicy,
    baseline: &str,
) -> Vec<String> {
    if scope.is_empty() {
        return Vec::new();
    }
    diff_paths_filtered(worktree, policy, baseline, "--diff-filter=D", |norm| {
        policy.is_scope_admitted(norm, scope)
    })
}

fn is_glob_or_dir_pattern(s: &str) -> bool {
    s.contains('*') || s.contains('?') || s.contains('[') || s.ends_with('/')
}

fn collect_literal_scope_paths(
    worktree: &Path,
    scope: &[String],
    policy: &WorkspacePathPolicy,
    found: &mut BTreeSet<String>,
) -> bool {
    let mut needs_walk = false;
    for expanded in scope.iter().flat_map(|e| expand_glob_braces(e)) {
        if is_glob_or_dir_pattern(&expanded) {
            needs_walk = true;
            continue;
        }
        let Some(norm) = normalize_rel_path(&expanded) else {
            continue;
        };
        match checked_child(worktree, Path::new(&norm)) {
            Ok(abs) if abs.is_dir() => needs_walk = true,
            Ok(abs) if abs.is_file() && policy.is_candidate_included(&norm) => {
                found.insert(norm);
            }
            _ => {}
        }
    }
    needs_walk
}

fn walk_admitted_files(
    worktree: &Path,
    scope: &[String],
    policy: &WorkspacePathPolicy,
    found: &mut BTreeSet<String>,
) {
    let opts = WalkOptions {
        ignore_requires_git: true,
        ..WalkOptions::default()
    };
    for path in workspace_files(worktree, opts, |n| {
        !matches!(n.to_str(), Some(".git" | ".worktrees"))
    }) {
        if let Ok(rel) = path.strip_prefix(worktree) {
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            if policy.is_candidate_included(&rel_str) && policy.is_scope_admitted(&rel_str, scope) {
                found.insert(rel_str);
            }
        }
    }
}

pub(super) fn scoped_worktree_files(
    worktree: &Path,
    scope: &[String],
    policy: &WorkspacePathPolicy,
) -> Vec<String> {
    if scope.is_empty() || !worktree.exists() {
        return Vec::new();
    }
    let mut found = BTreeSet::new();
    if collect_literal_scope_paths(worktree, scope, policy, &mut found) {
        walk_admitted_files(worktree, scope, policy, &mut found);
    }
    found.into_iter().collect()
}
