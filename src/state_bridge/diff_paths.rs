//! Git diff path collection scoped to workspace path policy.

use acdd_core::git::{git_command, git_common_dir};
use acdd_core::path_policy::normalize_rel_path;
use std::collections::BTreeSet;
use std::path::Path;

pub(super) fn effective_baseline_ref(baseline_ref: Option<&str>) -> &str {
    baseline_ref
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('-'))
        .unwrap_or("HEAD")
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
pub(crate) fn collect_staged_diff_paths(worktree: &Path) -> BTreeSet<String> {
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
pub(crate) fn collect_active_diff_paths(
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

/// Resolves `--staged`, `--changed`, or `--base` diff scoping into `(diff_paths, baseline_ref, staged)`.
#[cfg(feature = "lint")]
pub(crate) fn resolve_lint_diff_scope(
    worktree: &Path,
    staged: bool,
    changed: bool,
    base: Option<&str>,
) -> anyhow::Result<(Option<Vec<String>>, Option<String>, bool)> {
    match (staged, changed, base) {
        (false, false, None) => Ok((None, None, false)),
        (true, false, None) => {
            acdd_core::git::ensure_git_repo(worktree)?;
            let head = acdd_core::git::git_head_oid(worktree)?.map(|_| "HEAD".to_owned());
            let paths = collect_staged_diff_paths(worktree).into_iter().collect();
            Ok((Some(paths), head, true))
        }
        (false, true, None) => {
            acdd_core::git::ensure_git_repo(worktree)?;
            let head = acdd_core::git::git_head_oid(worktree)?.map(|_| "HEAD".to_owned());
            let mut paths = collect_active_diff_paths(worktree, None);
            if head.is_none() {
                paths.extend(collect_staged_diff_paths(worktree));
            }
            Ok((Some(paths.into_iter().collect()), head, false))
        }
        (false, false, Some(base_ref)) => {
            acdd_core::git::ensure_git_repo(worktree)?;
            let trimmed = base_ref.trim();
            anyhow::ensure!(
                !trimmed.is_empty() && !trimmed.starts_with('-'),
                "invalid --base ref '{base_ref}'"
            );
            let resolved = acdd_core::git::resolve_git_tree_or_commit(worktree, trimmed).is_ok();
            let paths = collect_active_diff_paths(worktree, resolved.then_some(trimmed));
            Ok((
                Some(paths.into_iter().collect()),
                Some(trimmed.to_owned()),
                false,
            ))
        }
        _ => anyhow::bail!("--staged, --changed, and --base are mutually exclusive"),
    }
}
