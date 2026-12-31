//! Worktree-aware code-map path candidate resolution (pure path logic, zero `acdd_code` coupling).

use acdd_core::config::Adapter;
use acdd_core::git::primary_worktree_root;
use std::path::{Path, PathBuf};

/// Worktree workspace adapter wrapper kept for `spec_domain` (`resolve_worktree_config(...).adapter`).
pub(crate) struct WorktreeConfig {
    pub(crate) adapter: Adapter,
}

pub(crate) fn resolve_worktree_config(
    root: &Path,
    worktree: &Path,
    fallback: &Adapter,
    _unused: &(),
) -> anyhow::Result<WorktreeConfig> {
    let adapter = super::common::resolve_worktree_adapter(root, worktree, fallback)?;
    Ok(WorktreeConfig { adapter })
}

fn strip_override_rel(code_db: Option<&Path>, prefixes: &[&Path]) -> Option<PathBuf> {
    let abs = code_db.filter(|p| p.is_absolute())?;
    let canon = acdd_core::fs::path_identity::canonicalize_macos_var(abs);
    prefixes.iter().find_map(|prefix| {
        canon
            .strip_prefix(acdd_core::fs::path_identity::canonicalize_macos_var(prefix))
            .ok()
            .map(Path::to_path_buf)
    })
}

pub(crate) fn worktree_code_db_candidate(
    root: &Path,
    worktree: &Path,
    code_db: Option<&Path>,
) -> (PathBuf, PathBuf) {
    let primary = primary_worktree_root(worktree)
        .or_else(|| primary_worktree_root(root))
        .unwrap_or_else(|| root.to_path_buf());
    let wt_override = strip_override_rel(code_db, &[worktree, &primary, root]);
    let primary_override = strip_override_rel(code_db, &[worktree, root]);
    let wt_candidate =
        acdd_core::config::resolve_code_db_path(worktree, wt_override.as_deref().or(code_db));
    let primary_candidate =
        acdd_core::config::resolve_code_db_path(&primary, primary_override.as_deref().or(code_db));
    (wt_candidate, primary_candidate)
}

#[cfg(test)]
#[test]
fn worktree_code_db_candidate_resolves_absolute_override_per_root() {
    let primary = Path::new("/ws-primary");
    let nested = primary.join(".worktrees/wt");
    let own_db = nested.join(".acdd/code.sqlite");
    let primary_db = primary.join(".acdd/code.sqlite");
    for (code_db, wt_expected, primary_expected) in [
        (Some(&own_db), own_db.clone(), primary_db.clone()),
        (Some(&primary_db), own_db.clone(), primary_db.clone()),
        (
            None,
            nested.join(".acdd/code-map.sqlite"),
            primary.join(".acdd/code-map.sqlite"),
        ),
    ] {
        let (wt, pr) = worktree_code_db_candidate(primary, &nested, code_db.map(PathBuf::as_path));
        assert_eq!(wt, wt_expected, "worktree candidate for {code_db:?}");
        assert_eq!(pr, primary_expected, "primary candidate for {code_db:?}");
    }
}
