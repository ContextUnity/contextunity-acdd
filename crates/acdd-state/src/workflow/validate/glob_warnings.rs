//! Empty-glob warnings for declared `paths.<name>` and referenced `specs.<name>` lenses.

use crate::workflow::schema::{ContextEntry, GateDef, ResolvedWorkflow};
use acdd_core::config::SpecConfig;
use acdd_core::path_policy::{normalize_rel_path, should_skip_walk_dir, WorkspacePathPolicy};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn collect_referenced_spec_lenses(
    gates: &[GateDef],
    spec_collections: &BTreeMap<String, SpecConfig>,
    out: &mut BTreeMap<String, Vec<String>>,
) {
    for gate in gates {
        for entry in gate
            .scope
            .iter()
            .map(String::as_str)
            .chain(gate.context.iter().map(ContextEntry::as_str))
        {
            if let Some(name) = entry.strip_prefix("specs.") {
                let cols = acdd_core::spec::matching_spec_collections(spec_collections, name);
                if !cols.is_empty() {
                    out.entry(entry.to_owned()).or_insert_with(|| {
                        cols.into_iter()
                            .flat_map(|(_, col)| col.patterns().into_iter().map(str::to_owned))
                            .collect()
                    });
                }
            }
        }
        if !gate.gates.is_empty() {
            collect_referenced_spec_lenses(&gate.gates, spec_collections, out);
        }
        if let Some(ref sw) = gate.swarm {
            collect_referenced_spec_lenses(&sw.gates, spec_collections, out);
        }
    }
}

fn scan_dir_for_pending_globs(
    root: &Path,
    dir: &Path,
    policy: &WorkspacePathPolicy,
    (ignored_names, gitignored): (&BTreeSet<String>, &BTreeSet<String>),
    pending: &mut BTreeMap<String, Vec<String>>,
    stack: &mut Vec<PathBuf>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<_> = entries.flatten().collect();
    children.sort_by_key(|e| e.file_name());
    for entry in children {
        let Some(ft) = entry.file_type().ok().filter(|ft| !ft.is_symlink()) else {
            continue;
        };
        let path = entry.path();
        let Some(rel) = path
            .strip_prefix(root)
            .ok()
            .and_then(|rel| normalize_rel_path(&rel.to_string_lossy()))
            .filter(|rel| !gitignored.contains(rel))
        else {
            continue;
        };
        if ft.is_dir() {
            let name = entry.file_name();
            let parent = dir.file_name().and_then(|p| p.to_str());
            if !should_skip_walk_dir(parent, name.to_string_lossy().as_ref(), ignored_names) {
                stack.push(path);
            }
        } else if ft.is_file() {
            pending.retain(|_, globs| !policy.is_scope_admitted(&rel, globs));
            if pending.is_empty() {
                break;
            }
        }
    }
}

/// Emit structured validation warnings for any declared `paths.<name>` or referenced `specs.<name>`
/// whose globs are empty or match zero non-symlink regular files under `root`.
pub fn collect_workflow_glob_warnings(
    root: &Path,
    profile_path: &str,
    profile: &ResolvedWorkflow,
    spec_collections: &BTreeMap<String, SpecConfig>,
    warnings: &mut Vec<Value>,
) {
    let mut checked: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, globs) in &profile.paths {
        checked.insert(format!("paths.{name}"), globs.clone());
    }
    collect_referenced_spec_lenses(&profile.gates, spec_collections, &mut checked);
    if checked.is_empty() {
        return;
    }

    let mut pending: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (lens, globs) in checked {
        if globs.is_empty() {
            warnings.push(json!({
                "code": "EMPTY_GLOB_MATCH",
                "path": profile_path,
                "lens": lens,
                "globs": globs,
                "message": format!("workflow lens '{lens}' has an empty glob list and matches 0 files"),
            }));
        } else {
            pending.insert(lens, globs);
        }
    }
    if pending.is_empty() {
        return;
    }

    let policy = WorkspacePathPolicy::default();
    let ignored_names = acdd_core::config::load_checkout_adapter(root)
        .map(|adapter| adapter.ignored_names)
        .unwrap_or_default();
    let gitignored = acdd_core::git::collect_gitignored_paths(root);
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if pending.is_empty() {
            break;
        }
        scan_dir_for_pending_globs(
            root,
            &dir,
            &policy,
            (&ignored_names, &gitignored),
            &mut pending,
            &mut stack,
        );
    }

    for (lens, globs) in pending {
        warnings.push(json!({
            "code": "EMPTY_GLOB_MATCH",
            "path": profile_path,
            "lens": lens,
            "globs": globs,
            "message": format!("workflow lens '{lens}' globs {globs:?} matched 0 files"),
        }));
    }
}
