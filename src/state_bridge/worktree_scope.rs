//! Worktree file enumeration via `acdd_core::fs::walk` (with compiler-pinned `index_generation` stub for W5 `score_baseline.rs`).

use acdd_code::reader::codemap::CodeMapReader;
use acdd_core::fs::confined_io::checked_child;
use acdd_core::fs::walk::{nested_files_ignoring, WalkOptions};
use acdd_core::path_policy::{expand_glob_braces, normalize_rel_path, WorkspacePathPolicy};
use acdd_core::response::{Detail, QueryOptions};
use std::collections::BTreeSet;
use std::path::Path;

/// Compiler-pinned transitional stub for untouched W5 `score_baseline.rs`.
pub(super) fn index_generation(reader: Option<&CodeMapReader>) -> String {
    let Some(reader) = reader else {
        return "no-index".to_owned();
    };
    let opts = QueryOptions {
        limit: 1,
        offset: 0,
        detail: Detail::Compact,
        generation: None,
    };
    reader // allow-discard: unreadable index reports "unknown" generation
        .generation(&opts)
        .unwrap_or_else(|_| "unknown".to_owned())
}

/// Expand `scope` entries (paths, directories, globs) into admitted candidate files of `worktree`.
pub(super) fn collect_scoped_worktree_files(
    worktree: &Path,
    scope: &[String],
    policy: &WorkspacePathPolicy,
) -> Vec<String> {
    if scope.is_empty() || !worktree.exists() {
        return Vec::new();
    }
    let mut found = BTreeSet::new();
    let mut needs_walk = false;
    for entry in scope {
        for expanded in expand_glob_braces(entry) {
            if expanded.contains('*')
                || expanded.contains('?')
                || expanded.contains('[')
                || expanded.ends_with('/')
            {
                needs_walk = true;
                continue;
            }
            let Some(norm) = normalize_rel_path(&expanded) else {
                continue;
            };
            let Ok(abs) = checked_child(worktree, Path::new(&norm)) else {
                continue;
            };
            if abs.is_dir() {
                needs_walk = true;
            } else if policy.is_candidate_included(&norm) && abs.is_file() {
                found.insert(norm);
            }
        }
    }
    if !needs_walk {
        return found.into_iter().collect();
    }
    for_each_candidate_file(worktree, policy, false, |_, rel_str| {
        if policy.is_scope_admitted(&rel_str, scope) {
            found.insert(rel_str);
        }
    });
    found.into_iter().collect()
}

/// Visit every policy-included candidate file of `worktree` with its absolute and relative path.
pub(super) fn for_each_candidate_file(
    worktree: &Path,
    policy: &WorkspacePathPolicy,
    skip_internal_artifacts: bool,
    mut f: impl FnMut(&Path, String),
) {
    let options = WalkOptions {
        ignore_requires_git: true,
        ..WalkOptions::default()
    };
    let mut ignored = BTreeSet::from([".git".to_owned(), ".worktrees".to_owned()]);
    if skip_internal_artifacts {
        ignored.insert("target".to_owned());
        ignored.insert(".acdd".to_owned());
    }
    let files = nested_files_ignoring(worktree, worktree, options, ignored);
    for path in files {
        let Ok(rel) = path.strip_prefix(worktree) else {
            continue;
        };
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if policy.is_candidate_included(&rel_str) {
            f(&path, rel_str);
        }
    }
}
