//! Explicit worktree and linked-workspace target root/database resolution.

use super::types::{rebase_invocation_settings, Server};
use acdd_core::fs::path_identity::canonicalize_macos_var;
use acdd_index::scanner;
use anyhow::Result;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

impl Server {
    /// Resolves an explicit worktree using a caller-supplied root [`scanner::Adapter`] when available.
    pub(crate) fn resolve_target_root_and_db_with_adapter(
        &self,
        requested_worktree: Option<&str>,
        root_adapter: Option<&scanner::Adapter>,
    ) -> Result<(PathBuf, PathBuf)> {
        let root = canonicalize_macos_var(&self.root.canonicalize()?);
        let target = match requested_worktree {
            None => root.clone(),
            Some(requested) => {
                let requested = requested.trim();
                if requested.is_empty() {
                    root.clone()
                } else {
                    let repository = acdd_core::git::primary_worktree_root(&root)
                        .map(|p| canonicalize_macos_var(&p))
                        .unwrap_or_else(|| root.clone());
                    let loaded_owned;
                    let adapter_ref = match root_adapter {
                        Some(adapter) => Some(adapter),
                        None => {
                            loaded_owned = self.adapter_for(&root).ok(); // allow-discard: allow root resolution without adapter
                            loaded_owned.as_ref()
                        }
                    };
                    let linked: Vec<(String, PathBuf)> = adapter_ref
                        .map(|adapter| {
                            adapter
                                .linked_workspaces
                                .iter()
                                .filter_map(|lw| {
                                    lw.path
                                        .canonicalize()
                                        .ok()
                                        .map(|p| (lw.name.clone(), canonicalize_macos_var(&p)))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    resolve_explicit_worktree_with_linked(&root, &repository, &linked, requested)?
                }
            }
        };
        let db = if target == root {
            self.db.clone()
        } else if let Some(settings) = &self.invocation {
            rebase_invocation_settings(settings, &target).code_db
        } else {
            let default_root_db = acdd_core::config::resolve_code_db_path(&root, None);
            let self_db = canonicalize_macos_var(&self.db);
            if self_db != default_root_db {
                self_db
                    .strip_prefix(&root)
                    .map(|rel| target.join(rel))
                    .unwrap_or_else(|_| self.db.clone())
            } else {
                acdd_core::config::resolve_code_db_path(&target, None)
            }
        };
        Ok((target, db))
    }
}

fn collect_worktree_candidates(
    repository: &std::path::Path,
    repo_common_dir: Option<&std::path::Path>,
    linked_workspaces: &[(String, PathBuf)],
) -> Result<BTreeSet<PathBuf>> {
    let mut candidates = BTreeSet::new();
    if repository.join(".git").exists() || acdd_core::git::git_common_dir(repository).is_ok() {
        let output =
            acdd_core::git::git_command(repository, &["worktree", "list", "--porcelain", "-z"])?;
        if !output.status.success() {
            anyhow::bail!(
                "WORKTREE_RESOLUTION_FAILED: could not list Git worktrees for '{}': {}",
                repository.display(),
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        let output = String::from_utf8(output.stdout)?;
        for field in output.split('\0') {
            if let Some(path) = field.strip_prefix("worktree ") {
                insert_worktree_candidate(std::path::Path::new(path), &mut candidates)?;
            }
        }
    }

    collect_dot_worktrees_candidates(
        &repository.join(".worktrees"),
        repo_common_dir,
        &mut candidates,
    )?;

    for (_, lw_path) in linked_workspaces {
        insert_worktree_candidate(lw_path, &mut candidates)?;
    }

    Ok(candidates)
}

fn collect_dot_worktrees_candidates(
    worktrees_dir: &std::path::Path,
    repo_common_dir: Option<&std::path::Path>,
    candidates: &mut BTreeSet<PathBuf>,
) -> Result<()> {
    let meta = match std::fs::symlink_metadata(worktrees_dir) {
        Ok(meta) if !meta.file_type().is_symlink() && meta.is_dir() => meta,
        Ok(_) => return Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let _ = meta;
    let entries = match std::fs::read_dir(worktrees_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let mut paths = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if !std::fs::symlink_metadata(&path)
            .is_ok_and(|entry_meta| entry_meta.file_type().is_symlink())
        {
            paths.push(path);
        }
    }
    paths.sort();
    for path in paths {
        if let Some(rcd) = repo_common_dir {
            let Ok(cand_common) = acdd_core::git::git_common_dir(&path) else {
                continue;
            };
            if canonicalize_macos_var(&cand_common) != rcd {
                continue;
            }
        }
        insert_worktree_candidate(&path, candidates)?;
    }
    Ok(())
}

fn is_owned_worktree_path(
    canon: &std::path::Path,
    root: &std::path::Path,
    repo_common_dir: Option<&std::path::Path>,
    linked_workspaces: &[(String, PathBuf)],
) -> bool {
    if let Some(rcd) = repo_common_dir {
        if canon == rcd || canon.starts_with(rcd) {
            return false;
        }
        // allow-discard: non-git path fails ownership check
        if let Ok(cand_common) = acdd_core::git::git_common_dir(canon) {
            if canonicalize_macos_var(&cand_common) == rcd {
                return true;
            }
        }
    }
    if canon == root {
        return true;
    }
    for (_, lw_path) in linked_workspaces {
        if canon == lw_path || canon.starts_with(lw_path) {
            return true;
        }
        if let (Ok(cand_common), Ok(lw_common)) = (
            acdd_core::git::git_common_dir(canon),
            acdd_core::git::git_common_dir(lw_path),
        ) {
            if canonicalize_macos_var(&cand_common) == canonicalize_macos_var(&lw_common) {
                return true;
            }
        }
    }
    repo_common_dir.is_none() && canon.starts_with(root)
}

fn resolve_explicit_worktree_with_linked(
    root: &std::path::Path,
    repository: &std::path::Path,
    linked_workspaces: &[(String, PathBuf)],
    requested: &str,
) -> Result<PathBuf> {
    let root = canonicalize_macos_var(&root.canonicalize()?);
    let repository = canonicalize_macos_var(&repository.canonicalize()?);
    if requested == "." {
        return Ok(root);
    }

    let repo_common_dir = acdd_core::git::git_common_dir(&repository) // allow-discard: non-git repo has no common dir
        .ok()
        .map(|p| canonicalize_macos_var(&p));

    let requested_path = std::path::Path::new(requested);
    if requested_path.is_absolute() || requested.contains('/') || requested.contains('\\') {
        return resolve_explicit_path_worktree(
            &root,
            requested,
            requested_path,
            repo_common_dir.as_deref(),
            linked_workspaces,
        );
    }

    let candidates =
        collect_worktree_candidates(&repository, repo_common_dir.as_deref(), linked_workspaces)?;

    let linked_names: BTreeMap<&std::path::Path, &str> = linked_workspaces
        .iter()
        .map(|(name, path)| (path.as_path(), name.as_str()))
        .collect();

    for tier in [
        WorktreeMatchTier::Exact,
        WorktreeMatchTier::Prefix,
        WorktreeMatchTier::Suffix,
        WorktreeMatchTier::Substring,
    ] {
        let mut first_match = None;
        let mut ambiguous = false;
        for candidate in &candidates {
            let alias = linked_names.get(candidate.as_path()).copied();
            if !candidate_matches_with_alias(candidate, alias, requested, tier) {
                continue;
            }
            if first_match.is_some() {
                ambiguous = true;
                break;
            }
            first_match = Some(candidate);
        }
        if ambiguous {
            let matches = candidates
                .iter()
                .filter(|candidate| {
                    let alias = linked_names.get(candidate.as_path()).copied();
                    candidate_matches_with_alias(candidate, alias, requested, tier)
                })
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join(", ");
            anyhow::bail!(
                "WORKTREE_AMBIGUOUS: '{requested}' matches {matches}. Do: pass a more specific worktree name or path."
            );
        }
        if let Some(candidate) = first_match {
            return Ok(candidate.clone());
        }
    }

    anyhow::bail!(
        "WORKTREE_NOT_FOUND: no worktree matching '{requested}'. Do: pass a path or unique worktree name."
    )
}

fn resolve_explicit_path_worktree(
    root: &std::path::Path,
    requested: &str,
    requested_path: &std::path::Path,
    repo_common_dir: Option<&std::path::Path>,
    linked_workspaces: &[(String, PathBuf)],
) -> Result<PathBuf> {
    let path = if requested_path.is_absolute() {
        requested_path.to_path_buf()
    } else {
        root.join(requested_path)
    };
    match std::fs::metadata(&path) {
        Ok(metadata) if metadata.is_dir() => {
            let canon = canonicalize_macos_var(&path.canonicalize()?);
            if !is_owned_worktree_path(&canon, root, repo_common_dir, linked_workspaces) {
                anyhow::bail!(
                    "WORKTREE_NOT_FOUND: explicit worktree path '{}' is outside this repository's git_common_dir and linked_workspaces",
                    path.display()
                );
            }
            Ok(canon)
        }
        Ok(_) => anyhow::bail!(
            "WORKTREE_NOT_FOUND: explicit worktree path '{}' is not a directory",
            path.display()
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            anyhow::bail!("WORKTREE_NOT_FOUND: explicit worktree path '{requested}' not found")
        }
        Err(error) => Err(error.into()),
    }
}

fn insert_worktree_candidate(
    path: &std::path::Path,
    candidates: &mut BTreeSet<PathBuf>,
) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {}
        Ok(metadata) if metadata.is_dir() => {
            candidates.insert(canonicalize_macos_var(&path.canonicalize()?));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum WorktreeMatchTier {
    Exact,
    Prefix,
    Suffix,
    Substring,
}

fn name_matches(name: &str, requested: &str, tier: WorktreeMatchTier) -> bool {
    match tier {
        WorktreeMatchTier::Exact => name == requested,
        WorktreeMatchTier::Prefix => {
            name.starts_with(requested) || matches_numeric_worktree_prefix(name, requested)
        }
        WorktreeMatchTier::Suffix => name.ends_with(requested),
        WorktreeMatchTier::Substring => name.contains(requested),
    }
}

fn candidate_matches_with_alias(
    path: &std::path::Path,
    alias: Option<&str>,
    requested: &str,
    tier: WorktreeMatchTier,
) -> bool {
    let dir_matches = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name_matches(name, requested, tier));
    dir_matches || alias.is_some_and(|name| name_matches(name, requested, tier))
}

fn matches_numeric_worktree_prefix(name: &str, requested: &str) -> bool {
    if requested.is_empty() || !requested.bytes().all(|byte| byte.is_ascii_digit()) {
        return false;
    }
    let digit_end = name
        .bytes()
        .position(|byte| !byte.is_ascii_digit())
        .unwrap_or(name.len());
    if digit_end == 0 || !name[digit_end..].is_empty() && !name[digit_end..].starts_with('-') {
        return false;
    }
    normalize_milestone_digits(&name[..digit_end]) == normalize_milestone_digits(requested)
}

fn normalize_milestone_digits(digits: &str) -> &str {
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        "0"
    } else {
        digits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_target_root_and_db_with_adapter_canonicalizes_root_and_preserves_db() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let expected_root = canonicalize_macos_var(
            &manifest_dir
                .canonicalize()
                .expect("manifest dir should canonicalize"),
        );
        let db = expected_root.join(".acdd").join("code-map.sqlite");
        let server = Server::new(manifest_dir, db.clone());

        let (resolved_none, resolved_db_none) = server
            .resolve_target_root_and_db_with_adapter(None, None)
            .expect("None worktree should resolve to canonical root");
        assert_eq!(resolved_none, expected_root);
        assert_eq!(resolved_db_none, db);

        let (resolved_dot, resolved_db_dot) = server
            .resolve_target_root_and_db_with_adapter(Some("."), None)
            .expect("dot worktree should resolve to canonical root");
        assert_eq!(resolved_dot, expected_root);
        assert_eq!(resolved_db_dot, db);

        let (resolved_blank, resolved_db_blank) = server
            .resolve_target_root_and_db_with_adapter(Some("   "), None)
            .expect("blank worktree should resolve to canonical root");
        assert_eq!(resolved_blank, expected_root);
        assert_eq!(resolved_db_blank, db);
    }
}
