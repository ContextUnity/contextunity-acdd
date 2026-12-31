//! Pure-FS lint directory reader (`zones` and enforced invariant IDs) with zero `acdd_code` coupling.

use acdd_core::config::Adapter;
use acdd_core::fs::walk::{nested_files_ignoring, WalkOptions};
use acdd_core::fs::ConfinedDir;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Local lint metadata parsed directly from `adapter.lint_dirs` YAML files.
#[derive(Debug, Default)]
pub(super) struct LocalLintMetadata {
    pub(super) zones: BTreeMap<String, Vec<String>>,
    pub(super) enforced_ids: BTreeSet<String>,
}

#[derive(Default, Deserialize)]
struct PartialLintFile {
    #[serde(default)]
    zones: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    rules: Vec<PartialLintRule>,
    #[serde(default)]
    settings: BTreeMap<String, PartialLintSetting>,
}

#[derive(Default, Deserialize)]
struct PartialLintRule {
    id: Option<String>,
    invariant: Option<String>,
    enabled: Option<bool>,
}

#[derive(Default, Deserialize)]
struct PartialLintSetting {
    invariant: Option<String>,
    enabled: Option<bool>,
}

fn record_invariant(
    target: &mut BTreeSet<String>,
    explicit: Option<&str>,
    fallback_id: Option<&str>,
) {
    if let Some(inv) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        target.insert(inv.to_owned());
        return;
    }
    if let Some(id) = fallback_id.map(str::trim).filter(|s| s.starts_with("INV-")) {
        target.insert(id.to_owned());
    }
}

/// Reads `zones` and enabled invariant IDs from all YAML files under `adapter.lint_dirs`.
pub(super) fn read_local_lint_metadata(worktree: &Path, adapter: &Adapter) -> LocalLintMetadata {
    let mut meta = LocalLintMetadata::default();
    let Ok(confined) = ConfinedDir::open(worktree) else {
        return meta;
    };
    let mut files = Vec::new();
    for dir_str in &adapter.lint_dirs {
        let dir = worktree.join(dir_str);
        if !dir.is_dir() {
            continue;
        }
        files.extend(nested_files_ignoring(
            worktree,
            &dir,
            WalkOptions::default(),
            adapter.ignored_names.clone(),
        ));
    }
    files.sort();
    for path in files {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !matches!(ext, "yaml" | "yml") {
            continue;
        }
        let Ok(rel) = path.strip_prefix(worktree) else {
            continue;
        };
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        let Ok(text) = confined.read_utf8(&rel_str) else {
            continue;
        };
        // allow-discard: ignore non-architecture YAML files (e.g. allowlists or partial drafts)
        let Ok(parsed) = serde_yaml::from_str::<PartialLintFile>(&text) else {
            continue;
        };
        for (zone, globs) in parsed.zones {
            meta.zones.entry(zone).or_default().extend(globs);
        }
        for rule in parsed.rules {
            if rule.enabled == Some(false) {
                continue;
            }
            record_invariant(
                &mut meta.enforced_ids,
                rule.invariant.as_deref(),
                rule.id.as_deref(),
            );
        }
        for (key, setting) in parsed.settings {
            if setting.enabled == Some(false) {
                continue;
            }
            record_invariant(
                &mut meta.enforced_ids,
                setting.invariant.as_deref(),
                Some(key.as_str()),
            );
        }
    }
    meta
}
