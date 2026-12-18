//! Per-rule compiled path membership (shared by arch rules, AST-pattern file selection, and the live edit pulse): a selector's globs compiled once from the live zone map and memoized per path.

use crate::db::lint::catalog::rules::{node_matches_selector, selector_admits_language};
use crate::db::lint::types::IndexedNode;
use acdd_core::path_policy::{normalize_rel_path, CompiledGlob};
use acdd_lint::ZoneSelector;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

/// Path admission of one selector (or glob list) for one rule evaluation; never outlives the zones it was built from.
///
/// Each distinct path is matched once; one instance serves one thread.
pub(in crate::db::lint) struct PathMembership {
    includes: Vec<CompiledGlob>,
    excludes: Vec<CompiledGlob>,
    scoped: bool,
    memo: RefCell<HashMap<Box<str>, bool>>,
}

fn compile<'a>(globs: impl Iterator<Item = &'a String>) -> Vec<CompiledGlob> {
    globs.map(|glob| CompiledGlob::new(glob)).collect()
}

impl PathMembership {
    fn new(includes: Vec<CompiledGlob>, excludes: Vec<CompiledGlob>, scoped: bool) -> Self {
        Self {
            includes,
            excludes,
            scoped,
            memo: RefCell::default(),
        }
    }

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
        Self::new(
            compile(selector.paths.iter().chain(zone_globs)),
            compile(selector.exclude_paths.iter()),
            selector.has_path_scope(),
        )
    }

    /// A glob list that admits only its matches (`owner_paths`, `entrypoints`); empty admits nothing.
    pub(in crate::db::lint) fn for_globs(globs: &[String]) -> Self {
        Self::new(compile(globs.iter()), Vec::new(), true)
    }

    pub(in crate::db::lint) fn admits(&self, path: &str) -> bool {
        if let Some(&known) = self.memo.borrow().get(path) {
            return known;
        }
        let admitted = normalize_rel_path(path).is_some_and(|norm| {
            let segs: Vec<&str> = norm.split('/').collect();
            let any = |globs: &[CompiledGlob]| globs.iter().any(|g| g.matches_segments(&segs));
            !any(&self.excludes) && (!self.scoped || any(&self.includes))
        });
        self.memo.borrow_mut().insert(path.into(), admitted);
        admitted
    }
}

/// One selector with its compiled path membership: `selector_matches_file` / `selector_matches_node` for a rule's hot loops.
pub(in crate::db::lint) struct SelectorPaths<'s> {
    pub(in crate::db::lint) selector: &'s ZoneSelector,
    /// The path criteria alone (exclusions, `paths`/`zones`): a necessary condition of every match.
    pub(in crate::db::lint) paths: PathMembership,
}

impl<'s> SelectorPaths<'s> {
    pub(in crate::db::lint) fn new(
        selector: &'s ZoneSelector,
        zones: &BTreeMap<String, Vec<String>>,
    ) -> Self {
        Self {
            selector,
            paths: PathMembership::for_selector(selector, zones),
        }
    }

    pub(in crate::db::lint) fn matches_file(&self, path: &str, file_lang: Option<&str>) -> bool {
        selector_admits_language(self.selector, file_lang) && self.paths.admits(path)
    }

    pub(in crate::db::lint) fn matches_node(
        &self,
        node: &IndexedNode,
        file_lang: Option<&str>,
    ) -> bool {
        node_matches_selector(self.selector, node, file_lang, |path, lang| {
            self.matches_file(path, lang)
        })
    }
}
