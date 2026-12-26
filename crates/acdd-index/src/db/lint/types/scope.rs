//! Lint target scope matching, package ownership lookup, and diff provenance.

use crate::db::commitments::{read_metadata_optional, MetadataKey};
use crate::db::paging;
use crate::db::reader::selectors::{path_bounds, strip_selector_uri_prefix};
use crate::languages::dependency_registry::DependencyRegistry;
use acdd_core::config::LinkedWorkspace;
use acdd_core::path_policy::{glob_matches, normalize_rel_path};
use anyhow::{ensure, Result};
use rusqlite::Connection;
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub(in crate::db::lint) struct LintScope {
    pub(in crate::db::lint) target: String,
    pub(in crate::db::lint) target_is_glob: bool,
    pub(in crate::db::lint) paths: Vec<String>,
    excluded_linked_workspaces: HashSet<String>,
}

fn load_excluded_linked_workspaces(conn: &Connection) -> Result<HashSet<String>> {
    let Some(linked_json) = read_metadata_optional(conn, MetadataKey::AdapterLinkedWorkspaces)?
    else {
        return Ok(HashSet::new());
    };
    let workspaces: Vec<LinkedWorkspace> = serde_json::from_str(&linked_json)?;
    Ok(workspaces
        .into_iter()
        .filter(|lw| !lw.lint)
        .map(|lw| lw.name)
        .collect())
}

/// Manifest-discovered package scope (nearest manifest directory) owning `path` for `language`.
pub(in crate::db::lint) fn manifest_package_scope<'a>(
    registry: Option<&'a DependencyRegistry>,
    language: &str,
    path: &str,
) -> Option<&'a str> {
    let profile = crate::languages::by_id(language)?;
    registry?.nearest_manifest_scope_for_path(profile.family(), path)
}

impl LintScope {
    pub(in crate::db::lint) fn from_request(
        conn: &Connection,
        target: Option<&str>,
        paths: Option<&[String]>,
    ) -> Result<Self> {
        let raw_target = target.unwrap_or("").trim();
        let stripped = strip_selector_uri_prefix(raw_target).trim_end_matches('/');
        ensure!(
            !stripped.starts_with('/')
                && !stripped
                    .split('/')
                    .any(|part| part == ".." || (part == "." && stripped != ".")),
            "lint target must be an indexed workspace-relative path or empty for the workspace"
        );
        let norm_target = if stripped.is_empty() || stripped == "." {
            String::new()
        } else {
            normalize_rel_path(stripped).unwrap_or_else(|| stripped.to_owned())
        };
        let target_is_glob = is_glob_pattern(&norm_target);
        if !norm_target.is_empty() && !target_is_glob {
            let (prefix, end) = path_bounds(&norm_target);
            let indexed = paging::count(
                conn,
                "SELECT count(*) FROM files WHERE status='indexed' AND (path=?1 OR (path>=?2 AND path<?3))",
                &[&norm_target, &prefix, &end],
            )?;
            ensure!(
                indexed > 0,
                "PATH_NOT_INDEXED: '{norm_target}' was not found in the indexed inventory"
            );
        }
        let norm_paths = paths
            .unwrap_or(&[])
            .iter()
            .filter_map(|p| {
                let t = p.trim().trim_end_matches('/');
                if t.is_empty() || t == "." {
                    None
                } else {
                    normalize_rel_path(t).or_else(|| Some(t.to_owned()))
                }
            })
            .collect();
        let excluded_linked_workspaces = load_excluded_linked_workspaces(conn)?;
        Ok(Self {
            target: norm_target,
            target_is_glob,
            paths: norm_paths,
            excluded_linked_workspaces,
        })
    }

    pub(in crate::db::lint) fn exact_prefix(&self) -> Option<&str> {
        (!self.target.is_empty() && !self.target_is_glob).then_some(self.target.as_str())
    }

    pub(in crate::db::lint) fn is_excluded_linked_workspace(&self, path: &str) -> bool {
        if self.excluded_linked_workspaces.is_empty() {
            return false;
        }
        if let Some(rest) = path.strip_prefix('[') {
            if let Some((ws_name, _)) = rest.split_once("]/") {
                return self.excluded_linked_workspaces.contains(ws_name);
            }
        }
        false
    }

    pub(in crate::db::lint) fn in_scope(&self, path: &str) -> bool {
        if self.is_excluded_linked_workspace(path) {
            return false;
        }
        let matches_target = if self.target.is_empty() {
            true
        } else if self.target_is_glob {
            glob_matches(&self.target, path)
        } else {
            path == self.target
                || (path.starts_with(&self.target)
                    && path.as_bytes().get(self.target.len()) == Some(&b'/'))
        };
        if !matches_target {
            return false;
        }
        if self.paths.is_empty() {
            return true;
        }
        self.paths.iter().any(|pat| {
            if is_glob_pattern(pat) {
                glob_matches(pat, path)
            } else {
                path == pat
                    || (path.starts_with(pat.as_str())
                        && path.as_bytes().get(pat.len()) == Some(&b'/'))
            }
        })
    }
}

pub(in crate::db::lint) fn is_glob_pattern(pattern: &str) -> bool {
    pattern.contains(['*', '?', '{'])
}

/// Explicit candidate diff provenance for diff-aware lint checks.
#[derive(Debug, Clone, Copy, Default)]
pub struct LintDiffContext<'a> {
    pub diff_paths: &'a [String],
    pub baseline_ref: Option<&'a str>,
    pub deferred_public_seams: &'a [String],
    pub custom_allow_path: Option<&'a std::path::Path>,
    pub bypass_allow: bool,
    /// Skip Git baseline suppression for `syntax.cognitive_complexity_exceeded` so every callable above the limit is listed.
    pub no_baseline: bool,
    /// Current sources are the Git index (`--staged`), not the working tree.
    pub staged: bool,
}
