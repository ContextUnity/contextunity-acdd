//! Per-run compiled path membership: a selector's globs compiled once from the live zone map.

use acdd_core::path_policy::{normalize_rel_path, CompiledGlob};
use acdd_lint::ZoneSelector;
use std::collections::BTreeMap;

/// Path admission of one selector (or glob list) for one evaluation; never outlives the zones it was built from.
pub(in crate::db::lint) struct PathMembership {
    includes: Vec<CompiledGlob>,
    excludes: Vec<CompiledGlob>,
    scoped: bool,
}

fn compile<'a>(globs: impl Iterator<Item = &'a String>) -> Vec<CompiledGlob> {
    globs.map(|glob| CompiledGlob::new(glob)).collect()
}

impl PathMembership {
    /// Mirrors `selector_matches_file`'s path rules: exclusions win, then `paths`/`zones` globs when the selector has a path scope.
    pub(in crate::db::lint) fn for_selector(
        selector: &ZoneSelector,
        zones: &BTreeMap<String, Vec<String>>,
    ) -> Self {
        let zone_globs = selector
            .zones
            .iter()
            .filter_map(|zone| zones.get(zone))
            .flatten();
        Self {
            includes: compile(selector.paths.iter().chain(zone_globs)),
            excludes: compile(selector.exclude_paths.iter()),
            scoped: selector.has_path_scope(),
        }
    }

    /// A glob list that admits only its matches (`owner_paths`, `entrypoints`); empty admits nothing.
    pub(in crate::db::lint) fn for_globs(globs: &[String]) -> Self {
        Self {
            includes: compile(globs.iter()),
            excludes: Vec::new(),
            scoped: true,
        }
    }

    pub(in crate::db::lint) fn admits(&self, path: &str) -> bool {
        let Some(norm) = normalize_rel_path(path) else {
            return false;
        };
        let segs: Vec<&str> = norm.split('/').collect();
        let any = |globs: &[CompiledGlob]| globs.iter().any(|g| g.matches_segments(&segs));
        !any(&self.excludes) && (!self.scoped || any(&self.includes))
    }
}
