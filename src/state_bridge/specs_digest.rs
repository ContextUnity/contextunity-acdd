//! Spec selector, collection digest, and gitignored spec-root discovery helpers.

use acdd_core::config::{Adapter, SpecConfig, ACDD_CONFIG_FILE};
use acdd_core::format::hash::sha256_hex;
use acdd_core::fs::confined_io::checked_child;
use acdd_core::fs::walk::{nested_files_ignoring, CompiledWalkIgnore, WalkOptions};
use acdd_core::fs::ConfinedDir;
use acdd_core::path_policy::normalize_rel_path;
use acdd_core::ports::DomainCheckReq;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

pub(super) fn combine_file_hashes(file_hashes: &BTreeMap<String, String>) -> String {
    let mut buf = String::new();
    for (path, digest) in file_hashes {
        buf.push_str(path);
        buf.push(':');
        buf.push_str(digest);
        buf.push('\n');
    }
    sha256_hex(buf.as_bytes())
}

pub(super) fn collect_spec_selectors<'a>(
    spec: &'a Option<String>,
    specs: &'a Option<Vec<String>>,
) -> Vec<&'a str> {
    let mut selectors = Vec::new();
    if let Some(ref single) = spec {
        selectors.push(single.trim());
    }
    if let Some(ref many) = specs {
        for s in many {
            selectors.push(s.trim());
        }
    }
    selectors
}

pub(super) fn collect_profile_dir_files(
    worktree: &Path,
    ignored_names: &BTreeSet<String>,
    dirs: &[String],
    max_depth: usize,
) -> Vec<PathBuf> {
    let options = WalkOptions {
        max_depth: Some(max_depth),
        ..WalkOptions::default()
    };
    dirs.iter()
        .filter_map(|dir| checked_child(worktree, Path::new(dir)).ok()) // allow-discard: skip unconfined profile dir
        .filter(|abs_dir| abs_dir.is_dir())
        .flat_map(|abs_dir| {
            nested_files_ignoring(worktree, &abs_dir, options, ignored_names.clone())
        })
        .collect()
}

pub(super) fn is_active_collection_spec_rel(rel: &str, col_cfg: &SpecConfig) -> bool {
    let Some(norm) = normalize_rel_path(rel) else {
        return false;
    };
    norm.ends_with(".md") && col_cfg.matches_rel_path(&norm) && !col_cfg.is_ignored_rel_path(&norm)
}

pub(super) fn compute_specs_digest(
    worktree: &Path,
    adapter: &Adapter,
    params: &Value,
    req: &DomainCheckReq,
    meta_key: &str,
) -> String {
    let mut digests: BTreeMap<String, String> = BTreeMap::new();
    let confined = ConfinedDir::open(worktree).ok(); // allow-discard: skip missing or unreadable worktree root in specs digest
    let mut record_file = |rel: &str| {
        // allow-discard: skip unconfined or non-regular file in specs digest
        if let Some(dir) = confined.as_ref() {
            if let Ok(bytes) = dir.read_bytes(rel) {
                digests.insert(rel.to_owned(), sha256_hex(&bytes));
            }
        }
    };
    record_file(ACDD_CONFIG_FILE);
    record_file(".acdd/workflows/default.yaml");
    let profile_files = |dirs| collect_profile_dir_files(worktree, &adapter.ignored_names, dirs, 3);
    for path in profile_files(&adapter.workflows_dirs)
        .into_iter()
        .chain(profile_files(&adapter.specs_dirs))
    {
        if let Ok(rel) = path.strip_prefix(worktree) {
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            record_file(&rel_str);
        }
    }
    let effective_cols = acdd_core::spec::effective_spec_collections(&adapter.specs);
    let col_dirs: Vec<(&SpecConfig, PathBuf)> = effective_cols
        .values()
        .flat_map(|col| {
            let dirs = col.resolve_dirs(worktree).unwrap_or_default(); // allow-discard: skip unresolvable spec dir in digest
            dirs.into_iter().map(move |dir| (col, dir))
        })
        .collect();
    let dirs = col_dirs.iter().map(|(_, dir)| dir.as_path());
    let gitignored: Vec<PathBuf> = gitignored_root_rels(worktree, &adapter.ignored_names, dirs)
        .into_iter()
        .map(|rel| worktree.join(rel))
        .collect();
    for (col, dir) in &col_dirs {
        let walked = nested_files_ignoring(
            worktree,
            dir,
            WalkOptions::default(),
            adapter.ignored_names.clone(),
        );
        for path in walked.chain(gitignored.iter().filter(|p| p.starts_with(dir)).cloned()) {
            if let Some(rel_str) = active_spec_rel_in_dir(worktree, dir, &path, col) {
                record_file(&rel_str);
            }
        }
    }
    #[derive(Serialize)]
    struct SpecsDigestMeta<'a> {
        params: &'a Value,
        changed_paths: &'a [String],
        admitted_scope: &'a [String],
    }
    let meta = serde_json::to_string(&SpecsDigestMeta {
        params,
        changed_paths: &req.changed_paths,
        admitted_scope: &req.admitted_scope,
    })
    .unwrap_or_default();
    digests.insert(meta_key.to_owned(), sha256_hex(meta.as_bytes()));
    combine_file_hashes(&digests)
}

fn active_spec_rel_in_dir(
    worktree: &Path,
    dir: &Path,
    path: &Path,
    col: &SpecConfig,
) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    if path.extension().and_then(|e| e.to_str()) != Some("md") || col.is_ignored_entry_name(name) {
        return None;
    }
    let in_ignored_dir = path.strip_prefix(dir).ok().is_some_and(|below| {
        below.parent().is_some_and(|parent| {
            parent.iter().any(|part| {
                part.to_str()
                    .is_some_and(|seg| col.is_ignored_dir_name(seg))
            })
        })
    });
    if in_ignored_dir {
        return None;
    }
    let rel_str = path
        .strip_prefix(worktree)
        .ok()?
        .to_string_lossy()
        .replace('\\', "/");
    is_active_collection_spec_rel(&rel_str, col).then_some(rel_str)
}

/// Gitignored untracked regular, non-symlink files below those collection `dirs` that are
/// themselves gitignored (the directory or an ancestor, e.g. `docs/memories/.retro`), which the
/// `.gitignore`-honouring walk hides. Ordinary gitignored files under non-gitignored collection
/// roots and paths pruned by the shared walk skip policy stay excluded.
pub(super) fn gitignored_root_rels<'a>(
    root: &Path,
    ignored_names: &BTreeSet<String>,
    dirs: impl IntoIterator<Item = &'a Path>,
) -> Vec<String> {
    let candidates: Vec<String> = dirs
        .into_iter()
        .filter_map(|dir| normalize_rel_path(dir.strip_prefix(root).ok()?.to_str()?))
        .collect();
    let ignored = acdd_core::git::filter_gitignored_dirs(root, &candidates);
    let roots: Vec<String> = candidates
        .into_iter()
        .filter(|rel| ignored.contains(rel))
        .collect();
    if roots.is_empty() {
        return Vec::new();
    }
    let compiled = CompiledWalkIgnore::new(ignored_names.clone());
    acdd_core::git::collect_gitignored_untracked_files(root)
        .into_iter()
        .filter(|rel| {
            roots.iter().any(|dir| {
                rel.strip_prefix(dir.as_str())
                    .is_some_and(|below| below.starts_with('/'))
            }) && !compiled.skips_rel_path(rel)
                && checked_child(root, Path::new(rel))
                    .is_ok_and(|abs| fs::symlink_metadata(abs).is_ok_and(|meta| meta.is_file()))
        })
        .collect()
}
