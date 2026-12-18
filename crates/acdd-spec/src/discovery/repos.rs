//! Git repository detection and linked workspace/repository resolution.

use crate::spec::SpecDocument;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::workspace_paths::canonical_root;
use acdd_core::git::git_common_dir;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Return `true` when `ws_path` is inside a Git repository.
pub fn is_git_repo(ws_path: &Path) -> bool {
    ws_path.join(".git").exists() || git_common_dir(ws_path).is_ok()
}

/// Resolve a linked workspace alias from `linked_workspaces` or per-spec `repositories:`.
pub fn resolve_linked_workspace_root(
    ws_alias: &str,
    raw_dep: &str,
    linked_workspaces: &BTreeMap<String, PathBuf>,
    spec_repos: &BTreeMap<String, PathBuf>,
) -> Result<PathBuf, AcddError> {
    let ws_path = linked_workspaces
        .get(ws_alias)
        .or_else(|| spec_repos.get(ws_alias))
        .ok_or_else(|| {
            AcddError::new(
                ErrorCode::SpecSchemaInvalid,
                format!("dependency '{raw_dep}' references unknown linked workspace '{ws_alias}'"),
            )
        })?;
    canonical_root(ws_path).map_err(|err| {
        AcddError::new(
            ErrorCode::SpecSchemaInvalid,
            format!(
                "linked workspace '{ws_alias}' path '{}' is invalid or confined-check failed: {err}",
                ws_path.display()
            ),
        )
    })
}

/// Resolve relative/absolute paths declared in `SpecDocument.repositories`.
pub fn resolve_spec_repositories(
    primary_root: &Path,
    spec_doc: &SpecDocument,
) -> BTreeMap<String, PathBuf> {
    let base = acdd_core::git::primary_worktree_root(primary_root)
        .filter(|primary| {
            primary != primary_root && {
                let rels: Vec<&Path> = spec_doc
                    .repositories
                    .iter()
                    .map(|r| Path::new(&r.path))
                    .filter(|p| p.is_relative())
                    .collect();
                !rels.is_empty()
                    && rels.iter().all(|p| primary.join(p).exists())
                    && !rels.iter().all(|p| primary_root.join(p).exists())
            }
        })
        .unwrap_or_else(|| primary_root.to_path_buf());
    let mut map = BTreeMap::new();
    for r in &spec_doc.repositories {
        let p = Path::new(&r.path);
        map.insert(
            r.name.clone(),
            if p.is_relative() {
                base.join(p)
            } else {
                p.to_path_buf()
            },
        );
    }
    map
}
