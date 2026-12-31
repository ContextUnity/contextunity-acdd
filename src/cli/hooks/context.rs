//! Stage 1 of the HookPipeline (`ContextResolver`): worktree-aware target resolution and index-free fallback facts.
//!
//! When an agent runs from the primary repository root but targets `.worktrees/<name>/src/...` (either directly via
//! `read_file` or via `cd .worktrees/<name> && rg ...`), `.worktrees/` is gitignored at the primary root. This module
//! detects linked worktree prefixes and re-roots the target inside that worktree so detectors and `acdd.yaml` rules
//! stay accurate even when the worktree overlay index is missing or degraded.

use acdd_core::config::Adapter;
use acdd_core::fs::confined_io::{checked_child, open_confined_regular_readonly};
use acdd_core::path_policy::{normalize_rel_path_or_root, resolve_relative_path};
use super::decision::HookFacts;
use acdd_core::ports::code_client::HookPathSummary;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

const WORKTREES_PREFIX: &str = ".worktrees/";
const FALLBACK_LINE_CAP: u32 = 200;

/// Target resolved to its owning checkout root (either the active `target_root` or a linked `.worktrees/<name>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ResolvedTarget {
    /// Owning checkout root for this target.
    pub checkout_root: PathBuf,
    /// Relative path inside `checkout_root` (`""` is the checkout root).
    pub rel_path: String,
    /// Linked worktree identifier (e.g. `".worktrees/CODE-001"`) when re-rooted from the primary checkout.
    pub worktree_label: Option<String>,
}

/// Resolves `raw` against `target_root` + `cwd`, re-rooting `.worktrees/<name>/...` paths into their worktree
/// checkout when that worktree directory exists under `primary_root`.
pub(super) fn resolve_target(
    primary_root: &Path,
    target_root: &Path,
    canonical_target: &Path,
    cwd: Option<&str>,
    raw: &str,
) -> Option<ResolvedTarget> {
    let rel = resolve_within(target_root, canonical_target, cwd, raw)?;
    if let Some(rerooted) = maybe_reroot_worktree(primary_root, &rel) {
        return Some(rerooted);
    }
    Some(ResolvedTarget {
        checkout_root: target_root.to_path_buf(),
        rel_path: rel,
        worktree_label: None,
    })
}

fn maybe_reroot_worktree(primary_root: &Path, rel: &str) -> Option<ResolvedTarget> {
    let rest = rel.strip_prefix(WORKTREES_PREFIX)?;
    let (wt_name, inner) = match rest.split_once('/') {
        Some((name, sub)) => (name, sub),
        None => (rest, ""),
    };
    if wt_name.is_empty() || wt_name == "." || wt_name == ".." {
        return None;
    }
    let wt_rel = format!("{WORKTREES_PREFIX}{wt_name}");
    // allow-discard: non-confined or missing worktree path falls back to primary checkout resolution
    let wt_root = checked_child(primary_root, Path::new(&wt_rel)).ok()?;
    if !wt_root.is_dir() {
        return None;
    }
    if !inner.is_empty() && checked_child(&wt_root, Path::new(inner)).is_err() {
        return None;
    }
    Some(ResolvedTarget {
        checkout_root: wt_root,
        rel_path: inner.to_owned(),
        worktree_label: Some(wt_rel),
    })
}

/// Workspace-relative path (`""` is the root) of `raw` resolved against `cwd`; `None` when it escapes the checkout
/// or crosses a symlink.
pub(super) fn resolve_within(
    target_root: &Path,
    canonical: &Path,
    cwd: Option<&str>,
    raw: &str,
) -> Option<String> {
    let inside = |path: &Path| {
        let owned;
        let rel = match path
            .strip_prefix(target_root)
            .or_else(|_| path.strip_prefix(canonical))
        {
            Ok(rel) => rel,
            Err(_) => {
                // allow-discard: best-effort hook target resolution falls back to parent canonicalization
                owned = acdd_core::fs::canonicalize_path(path).ok().or_else(|| {
                    // allow-discard: non-resolvable parent yields None for hook skip
                    let parent = acdd_core::fs::canonicalize_path(path.parent()?).ok()?;
                    Some(parent.join(path.file_name()?))
                })?;
                owned.strip_prefix(canonical).ok()?
            }
        };
        Some(rel.to_string_lossy().replace('\\', "/"))
    };
    let base = match cwd.map(Path::new).filter(|c| c.is_absolute()) {
        Some(cwd) => inside(cwd)?,
        None => String::new(),
    };
    let raw_path = Path::new(raw);
    let rel = if raw_path.is_absolute() {
        resolve_relative_path("", &inside(raw_path)?)?
    } else {
        resolve_relative_path(&base, raw)?
    };
    (rel.is_empty() || checked_child(target_root, Path::new(&rel)).is_ok()).then_some(rel)
}

/// Index-free fallback facts derived strictly from `acdd.yaml` (`roots` / `docs`) and bounded filesystem metadata.
///
/// Used when the SQLite index or linked worktree overlay is unavailable (`OVERLAY_POLICY_DRIFT`, unbuilt index),
/// so static tool-routing reminders keep working without opening SQLite or suggesting noisy rebuilds on every call.
pub(super) fn fallback_facts(
    checkout_root: &Path,
    adapter: &Adapter,
    paths: &[String],
) -> HookFacts {
    let mut facts = HookFacts::default();
    for rel in paths {
        if let Some(fact) = classify_without_index(checkout_root, adapter, rel) {
            facts.paths.insert(rel.clone(), fact);
        }
    }
    facts
}

fn matches_configured_prefix<T: AsRef<Path>>(rel: &str, entries: &[T]) -> bool {
    if rel.is_empty() {
        return !entries.is_empty();
    }
    entries.iter().any(|entry| {
        let raw = entry.as_ref().to_string_lossy();
        let Some(norm) = normalize_rel_path_or_root(raw.trim()) else {
            return false;
        };
        norm.is_empty() || rel == norm || rel.starts_with(&format!("{norm}/"))
    })
}

fn classify_without_index(
    checkout_root: &Path,
    adapter: &Adapter,
    rel: &str,
) -> Option<HookPathSummary> {
    let in_docs = matches_configured_prefix(rel, &adapter.docs);
    let in_roots = matches_configured_prefix(rel, &adapter.roots);
    if !in_docs && !in_roots {
        return None;
    }
    if rel.is_empty() {
        return Some(HookPathSummary {
            is_file: false,
            is_doc: false,
            lines: 0,
            is_dir: true,
        });
    }
    // allow-discard: symlink or escape outside checkout skips index-free fallback fact
    let full = checked_child(checkout_root, Path::new(rel)).ok()?;
    if full.is_dir() {
        return Some(HookPathSummary {
            is_file: false,
            is_doc: in_docs,
            lines: 0,
            is_dir: true,
        });
    }
    if !full.is_file() {
        return None;
    }
    let lines = count_lines_capped(checkout_root, Path::new(rel), FALLBACK_LINE_CAP);
    Some(HookPathSummary {
        is_file: true,
        is_doc: in_docs || rel.ends_with(".md"),
        lines,
        is_dir: false,
    })
}

fn count_lines_capped(root: &Path, rel: &Path, cap: u32) -> u32 {
    let Ok(file) = open_confined_regular_readonly(root, rel) else {
        return 0;
    };
    let reader = BufReader::new(file);
    let mut count = 0u32;
    for line in reader.lines() {
        if line.is_err() {
            break;
        }
        count = count.saturating_add(1);
        if count >= cap {
            break;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_prefix_matching_matrix() {
        let entries = [PathBuf::from("src"), PathBuf::from("./crates/")];
        assert!(matches_configured_prefix("src/lib.rs", &entries));
        assert!(matches_configured_prefix("crates/core/a.rs", &entries));
        assert!(!matches_configured_prefix("website/index.md", &entries));
        assert!(matches_configured_prefix(
            "anything.rs",
            &[PathBuf::from(".")]
        ));
    }
}
