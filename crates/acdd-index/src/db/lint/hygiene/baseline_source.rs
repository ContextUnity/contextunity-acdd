//! The revision ratchet rules compare current sources against: a Git ref in live lint, baseline files in examples.

use acdd_core::lint::RuleExampleFile;
use acdd_core::path_policy::normalize_rel_path;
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

    /// Calls `on_source` with each path's baseline source (`None`: absent at the baseline revision).
    pub(in crate::db::lint) fn read(
        &self,
        paths: &[&str],
        mut on_source: impl FnMut(&str, Option<&str>),
    ) {
        match *self {
            Self::None => {}
            Self::Git(root, git_ref) => load_git_blobs(root, git_ref, paths, on_source),
            Self::Files(files) => {
                for &path in paths {
                    let file = files
                        .iter()
                        .find(|f| normalize_rel_path(&f.path).as_deref() == Some(path));
                    on_source(path, file.map(|f| f.code.as_str()));
                }
            }
        }
    }
}

fn load_git_blobs(
    root: &Path,
    git_ref: Option<&str>,
    paths: &[&str],
    mut on_source: impl FnMut(&str, Option<&str>),
) {
    if paths.is_empty() || acdd_core::git::ensure_git_repo(root).is_err() {
        return;
    }
    let bref = git_ref.unwrap_or("HEAD");
    let unborn_head = bref == "HEAD" && acdd_core::git::git_head_oid(root).ok().flatten().is_none();
    if unborn_head {
        for &path in paths {
            on_source(path, None);
        }
        return;
    }
    let specs: Vec<(&str, &str)> = paths.iter().map(|&p| (bref, p)).collect();
    if let Ok(blobs) = acdd_core::git::read_git_blobs_at_paths_batch(root, &specs, &[]) {
        for (&path, blob_res) in paths.iter().zip(blobs) {
            on_source(path, blob_res.ok().flatten().as_deref());
        }
    }
}
