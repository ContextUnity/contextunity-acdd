//! The revision ratchet rules compare current sources against: a Git ref in live lint, baseline files in examples.

use crate::db::lint::types::LintDiffContext;
use acdd_core::path_policy::normalize_rel_path;
use acdd_lint::RuleExampleFile;
use std::path::Path;

#[derive(Clone, Copy)]
pub(in crate::db::lint) enum BaselineSource<'a> {
    /// No baseline revision: ratchet rules report every finding.
    None,
    /// Blobs of the workspace's Git ref (`HEAD` when unset).
    Git(&'a Path, Option<&'a str>),
    /// Baseline files of an example fixture; a path without one is new.
    Files(&'a [RuleExampleFile]),
}

impl BaselineSource<'_> {
    /// Label of the baseline revision in findings.
    pub(in crate::db::lint) fn label(&self) -> &str {
        match self {
            Self::Git(_, git_ref) => git_ref.unwrap_or("HEAD"),
            _ => "the baseline",
        }
    }

    /// Why diff-scoped rules cannot compare against a baseline revision under `diff`: not a diff-scoped run, no baseline,
    /// or a revision Git cannot resolve. `None` when they can.
    pub(in crate::db::lint) fn unavailable(
        &self,
        diff: Option<&LintDiffContext<'_>>,
    ) -> Option<String> {
        match *self {
            Self::Files(_) => None,
            Self::None => Some("no baseline revision".to_owned()),
            Self::Git(..) if diff.is_none_or(|d| d.baseline_ref.is_none()) => {
                Some("not a diff-scoped run (use --staged, --changed, or --base)".to_owned())
            }
            Self::Git(root, _) => acdd_core::git::resolve_git_commit(root, self.label())
                .err()
                .map(|_| format!("baseline revision '{}' cannot be resolved", self.label())),
        }
    }

    /// Baseline paths whose content changed (where moved callables come from), each with the path Git renamed it to.
    /// A revision Git cannot diff against yields none; callers skip this for a revision `read` reported unavailable.
    pub(in crate::db::lint) fn changed_origins(&self) -> Vec<(String, Option<String>)> {
        match *self {
            Self::None => Vec::new(),
            Self::Git(root, _) => {
                let changes = acdd_core::git::git_diff_name_status(root, self.label());
                let changes = changes.unwrap_or_default().into_iter();
                changes
                    .filter(|c| !c.status.starts_with('A'))
                    .map(|c| match c.old_path {
                        Some(old) => (old, Some(c.path)),
                        None => (c.path, None),
                    })
                    .collect()
            }
            Self::Files(files) => files
                .iter()
                .filter_map(|f| Some((normalize_rel_path(&f.path)?, None)))
                .collect(),
        }
    }

    /// Calls `on_source` with each readable path's baseline source (`None`: absent at the baseline revision).
    /// Returns `false` when the baseline revision is known to be unavailable (no baseline, no Git repository, unborn `HEAD`, or an unreadable revision).
    pub(in crate::db::lint) fn read(
        &self,
        paths: &[&str],
        mut on_source: impl FnMut(&str, Option<&str>),
    ) -> bool {
        match *self {
            Self::None => false,
            Self::Git(root, git_ref) => load_git_blobs(root, git_ref, paths, on_source),
            Self::Files(files) => {
                for &path in paths {
                    let file = files
                        .iter()
                        .find(|f| normalize_rel_path(&f.path).as_deref() == Some(path));
                    on_source(path, file.map(|f| f.code.as_str()));
                }
                true
            }
        }
    }
}

fn load_git_blobs(
    root: &Path,
    git_ref: Option<&str>,
    paths: &[&str],
    mut on_source: impl FnMut(&str, Option<&str>),
) -> bool {
    if paths.is_empty() {
        return true;
    }
    if acdd_core::git::ensure_git_repo(root).is_err() {
        return false;
    }
    let bref = git_ref.unwrap_or("HEAD");
    // `cat-file` reports every path of an unresolvable revision missing, so resolve it first.
    if acdd_core::git::resolve_git_commit(root, bref).is_err() {
        let unborn_head =
            bref == "HEAD" && acdd_core::git::git_head_oid(root).ok().flatten().is_none();
        for &path in paths.iter().filter(|_| unborn_head) {
            on_source(path, None);
        }
        return false;
    }
    let specs: Vec<(&str, &str)> = paths.iter().map(|&p| (bref, p)).collect();
    let Ok(blobs) = acdd_core::git::read_git_blobs_at_paths_batch(root, &specs, &[]) else {
        return false;
    };
    // A path Git cannot read (for example, non-UTF-8 content) is unknown, never absent.
    for (&path, blob_res) in paths.iter().zip(blobs) {
        if let Ok(source) = blob_res {
            on_source(path, source.as_deref());
        }
    }
    true
}
