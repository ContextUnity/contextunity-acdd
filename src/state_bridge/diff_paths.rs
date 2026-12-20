//! Git diff path collection scoped to workspace path policy.

use acdd_core::git::{git_command, git_common_dir};
use acdd_core::path_policy::{normalize_rel_path, WorkspacePathPolicy};
use std::collections::BTreeSet;
use std::path::Path;

pub(super) fn effective_baseline_ref(baseline_ref: Option<&str>) -> &str {
    baseline_ref
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('-'))
        .unwrap_or("HEAD")
}

pub(super) fn collect_git_diff_paths(
    worktree: &Path,
    policy: &WorkspacePathPolicy,
    baseline: &str,
    diff_filter: &str,
    predicate: impl Fn(&str) -> bool,
) -> Vec<String> {
    collect_git_diff_paths_raw(worktree, baseline, diff_filter, |norm| {
        policy.is_candidate_included(norm) && predicate(norm)
    })
}

fn is_non_meta_rel(norm: &str) -> bool {
    !norm.starts_with(".git/") && !norm.starts_with(".acdd/")
}

fn collect_nul_git_paths_raw(
    worktree: &Path,
    args: &[&str],
    predicate: impl Fn(&str) -> bool,
) -> Vec<String> {
    if !worktree.join(".git").exists() && git_common_dir(worktree).is_err() {
        return Vec::new();
    }
    let Ok(out) = git_command(worktree, args) else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let mut paths = BTreeSet::new();
    for raw in out.stdout.split(|b| *b == 0).filter(|b| !b.is_empty()) {
        let rel = String::from_utf8_lossy(raw);
        if let Some(norm) = normalize_rel_path(&rel) {
            if predicate(&norm) {
                paths.insert(norm);
            }
        }
    }
    paths.into_iter().collect()
}

fn collect_git_diff_paths_raw(
    worktree: &Path,
    baseline: &str,
    diff_filter: &str,
    predicate: impl Fn(&str) -> bool,
) -> Vec<String> {
    if baseline.starts_with('-') {
        return Vec::new();
    }
    collect_nul_git_paths_raw(
        worktree,
        &[
            "diff",
            "--name-only",
            diff_filter,
            "--no-renames",
            "-z",
            baseline,
            "--",
        ],
        predicate,
    )
}

/// Collect workspace-relative staged changes (`--cached`) against `HEAD`.
#[cfg(feature = "lint")]
pub(super) fn collect_staged_diff_paths(worktree: &Path) -> BTreeSet<String> {
    collect_nul_git_paths_raw(
        worktree,
        &[
            "diff",
            "--cached",
            "--name-only",
            "--diff-filter=ACDMR",
            "--no-renames",
            "-z",
            "--",
        ],
        is_non_meta_rel,
    )
    .into_iter()
    .collect()
}

/// Collect workspace-relative tracked changes against `baseline_ref` (or `HEAD`) plus untracked
/// non-ignored files in `worktree`. Works uniformly for code, docs, workflows, and instructions.
pub(super) fn collect_active_diff_paths(
    worktree: &Path,
    baseline_ref: Option<&str>,
) -> BTreeSet<String> {
    let baseline = effective_baseline_ref(baseline_ref);
    let mut paths: BTreeSet<String> =
        collect_git_diff_paths_raw(worktree, baseline, "--diff-filter=ACMR", is_non_meta_rel)
            .into_iter()
            .collect();
    paths.extend(collect_nul_git_paths_raw(
        worktree,
        &["ls-files", "--others", "--exclude-standard", "-z"],
        is_non_meta_rel,
    ));
    paths
}
