//! Worktree directory walking and digest helpers for `DocsDomainProvider`.

use super::super::specs_digest::combine_file_hashes;
use acdd_core::format::hash::sha256_hex;
use acdd_core::fs::confined_io::checked_child;
use acdd_core::fs::walk::{nested_files_ignoring, nested_files_ignoring_for_globs, WalkOptions};
use acdd_core::fs::workspace_paths::is_doc_path;
use acdd_core::fs::ConfinedDir;
use acdd_core::path_policy::{
    expand_glob_braces, normalize_rel_path, scopes_overlap, CompiledGlobSet, WorkspacePathPolicy,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

pub(super) fn compute_docs_digest(
    root: &Path,
    scope: Option<&[String]>,
    policy: &WorkspacePathPolicy,
) -> String {
    let mut digests: BTreeMap<String, String> = BTreeMap::new();
    let scope_globs = scope
        .filter(|list| !list.is_empty())
        .map(CompiledGlobSet::new);
    let matched = collect_matching_worktree_files_where(root, |rel| {
        if !is_doc_path(rel) {
            return false;
        }
        if let (Some(scope_list), Some(compiled)) = (scope, scope_globs.as_ref()) {
            if !compiled.matches(rel) && !policy.is_scope_admitted(rel, scope_list) {
                return false;
            }
        }
        true
    });
    // allow-discard: missing or unreadable root yields empty docs digest
    if let Ok(confined) = ConfinedDir::open(root) {
        for (_, rel) in matched {
            if let Ok(bytes) = confined.read_bytes(&rel) {
                digests.insert(rel, sha256_hex(&bytes));
            }
        }
    }
    combine_file_hashes(&digests)
}

/// Calls `on_prefix` with each brace variant's literal leading segments and whether a wildcard
/// segment follows; variants that are not normalized workspace-relative paths are skipped.
fn for_each_glob_literal_prefix<F>(pattern: &str, mut on_prefix: F)
where
    F: FnMut(&[&str], bool),
{
    for variant in expand_glob_braces(pattern) {
        let Some(normalized) = normalize_rel_path(&variant) else {
            continue;
        };
        const WILDCARDS: [char; 3] = ['*', '?', '['];
        let literal_segs: Vec<&str> = normalized
            .split('/')
            .take_while(|seg| !seg.contains(WILDCARDS))
            .collect();
        on_prefix(&literal_segs, normalized.contains(WILDCARDS));
    }
}

pub(super) fn collect_matching_worktree_files_for_globs<F>(
    worktree: &Path,
    globs: &[String],
    mut accept: F,
) -> Vec<(PathBuf, String)>
where
    F: FnMut(&str) -> bool,
{
    if globs.is_empty() {
        return Vec::new();
    }
    let glob_set = CompiledGlobSet::new(globs);
    let (walk_roots, direct_files) = partition_glob_walk_targets(worktree, globs);
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut out = Vec::new();
    for rel in direct_files {
        if !accept(&rel) || !seen.insert(rel.clone()) {
            continue;
        }
        // allow-discard: skip paths failing worktree confinement
        if let Ok(abs) = checked_child(worktree, Path::new(&rel)) {
            if fs::symlink_metadata(&abs)
                .is_ok_and(|meta| meta.is_file() && !meta.file_type().is_symlink())
            {
                out.push((abs, rel));
            }
        }
    }
    for root_dir in walk_roots {
        for (abs, rel) in
            collect_matching_worktree_files_under_where(worktree, &root_dir, Some(&glob_set), |r| {
                accept(r)
            })
        {
            if seen.insert(rel.clone()) {
                out.push((abs, rel));
            }
        }
    }
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

fn partition_glob_walk_targets(
    worktree: &Path,
    globs: &[String],
) -> (BTreeSet<PathBuf>, BTreeSet<String>) {
    let mut walk_roots = BTreeSet::new();
    let mut direct_files = BTreeSet::new();
    for pattern in globs {
        for_each_glob_literal_prefix(pattern, |literal_segs, has_wildcard| {
            if has_wildcard && literal_segs.is_empty() {
                walk_roots.insert(worktree.to_path_buf());
                return;
            }
            if literal_segs.is_empty() {
                return;
            }
            let prefix = literal_segs.join("/");
            // allow-discard: skip glob prefixes failing worktree confinement
            if let Ok(abs) = checked_child(worktree, Path::new(&prefix)) {
                if abs.is_dir() {
                    walk_roots.insert(abs);
                } else if !has_wildcard && abs.is_file() {
                    direct_files.insert(prefix);
                }
            }
        });
    }
    (walk_roots, direct_files)
}

pub(super) fn collect_matching_worktree_files_where<F>(
    worktree: &Path,
    accept: F,
) -> Vec<(PathBuf, String)>
where
    F: FnMut(&str) -> bool,
{
    collect_matching_worktree_files_under_where(worktree, worktree, None, accept)
}

fn collect_matching_worktree_files_under_where<F>(
    worktree: &Path,
    start_dir: &Path,
    include_globs: Option<&CompiledGlobSet>,
    mut accept: F,
) -> Vec<(PathBuf, String)>
where
    F: FnMut(&str) -> bool,
{
    if !start_dir.is_dir() {
        return Vec::new();
    }
    let ignored_names = acdd_core::config::load_checkout_adapter(worktree)
        .map(|adapter| adapter.ignored_names)
        .unwrap_or_default();
    let entries: Vec<PathBuf> = match include_globs {
        Some(globs) => nested_files_ignoring_for_globs(
            worktree,
            start_dir,
            WalkOptions::default(),
            ignored_names,
            globs.clone(),
        )
        .collect(),
        None => nested_files_ignoring(worktree, start_dir, WalkOptions::default(), ignored_names)
            .collect(),
    };
    let mut out = Vec::new();
    for entry in entries {
        let Ok(rel_raw) = entry.strip_prefix(worktree) else {
            continue;
        };
        let Some(rel) = normalize_rel_path(&rel_raw.to_string_lossy()) else {
            continue;
        };
        if !accept(&rel) {
            continue;
        }
        let Ok(abs) = checked_child(worktree, Path::new(&rel)) else {
            continue;
        };
        if fs::symlink_metadata(&abs)
            .is_ok_and(|meta| meta.is_file() && !meta.file_type().is_symlink())
        {
            out.push((abs, rel));
        }
    }
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

fn collect_pattern_agent_dirs(
    worktree: &Path,
    pattern: &str,
    found: &mut BTreeMap<String, bool>,
    walk_roots: &mut BTreeSet<PathBuf>,
) {
    for_each_glob_literal_prefix(pattern, |literal_segs, has_wildcard| {
        let mut prefix = String::new();
        for seg in literal_segs {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(seg);
            let cand = format!("{prefix}/AGENTS.md");
            if checked_child(worktree, Path::new(&cand)).is_ok_and(|p| p.is_file()) {
                found.insert(cand, true);
            }
        }
        if has_wildcard && prefix.is_empty() {
            walk_roots.insert(worktree.to_path_buf());
        } else if !prefix.is_empty() {
            // allow-discard: skip pattern dirs failing worktree confinement
            if let Ok(abs) = checked_child(worktree, Path::new(&prefix)) {
                if abs.is_dir() {
                    walk_roots.insert(abs);
                }
            }
        }
    });
}

fn walk_agents_md_root(
    worktree: &Path,
    root_dir: &Path,
    admitted_scope: &[String],
    policy: &WorkspacePathPolicy,
    found: &mut BTreeMap<String, bool>,
) {
    for (_, rel) in collect_matching_worktree_files_under_where(worktree, root_dir, None, |rel| {
        if rel == "AGENTS.md" || !rel.ends_with("/AGENTS.md") {
            return false;
        }
        let Some(dir_rel) = rel.rsplit_once('/').map(|(d, _)| d.to_owned()) else {
            return false;
        };
        scopes_overlap(admitted_scope, &[dir_rel]) || policy.is_scope_admitted(rel, admitted_scope)
    }) {
        found.entry(rel).or_insert(false);
    }
}

pub(super) fn collect_scoped_agents_md(
    worktree: &Path,
    admitted_scope: &[String],
    policy: &WorkspacePathPolicy,
) -> BTreeMap<String, bool> {
    let mut found = BTreeMap::new();
    if admitted_scope.is_empty() || !worktree.exists() {
        return found;
    }

    let mut walk_roots: BTreeSet<PathBuf> = BTreeSet::new();
    for pattern in admitted_scope {
        collect_pattern_agent_dirs(worktree, pattern, &mut found, &mut walk_roots);
    }
    for root_dir in walk_roots {
        walk_agents_md_root(worktree, &root_dir, admitted_scope, policy, &mut found);
    }

    found
}
