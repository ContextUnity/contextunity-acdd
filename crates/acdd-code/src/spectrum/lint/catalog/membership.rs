//! Per-rule compiled path membership (shared by arch rules, AST-pattern file selection, and the live edit pulse): a selector's globs compiled once from the live zone map and memoized per path.

use crate::lint_contract::ZoneSelector;
use crate::spectrum::lint::catalog::rules::{node_matches_selector, selector_admits_language};
use crate::spectrum::lint::types::IndexedNode;
use acdd_core::path_policy::{normalize_rel_path, CompiledGlob};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

/// Path admission of one selector (or glob list) for one rule evaluation; never outlives the zones it was built from.
///
/// Each distinct path is matched once; one instance serves one thread.
pub(crate) struct PathMembership {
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
    pub(crate) fn for_selector(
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
    pub(crate) fn for_globs(globs: &[String]) -> Self {
        Self::new(compile(globs.iter()), Vec::new(), true)
    }

    pub(crate) fn admits(&self, path: &str) -> bool {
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
pub(crate) struct SelectorPaths<'s> {
    pub(crate) selector: &'s ZoneSelector,
    /// The path criteria alone (exclusions, `paths`/`zones`): a necessary condition of every match.
    pub(crate) paths: PathMembership,
    symbol_globs: Option<acdd_core::path_policy::CompiledGlobSet>,
    literal_symbols: Vec<(&'s str, crate::store::reader::selectors::SymbolSelector)>,
}

impl<'s> SelectorPaths<'s> {
    pub(crate) fn new(selector: &'s ZoneSelector, zones: &BTreeMap<String, Vec<String>>) -> Self {
        let mut globs = Vec::new();
        let mut literal_symbols = Vec::new();
        for sym in &selector.symbols {
            if sym.contains('*') || sym.contains('?') {
                globs.push(sym.clone());
            } else {
                literal_symbols.push((
                    sym.as_str(),
                    crate::store::reader::selectors::SymbolSelector::new(sym),
                ));
            }
        }
        Self {
            selector,
            paths: PathMembership::for_selector(selector, zones),
            symbol_globs: (!globs.is_empty())
                .then(|| acdd_core::path_policy::CompiledGlobSet::new(&globs)),
            literal_symbols,
        }
    }

    pub(crate) fn matches_file(&self, path: &str, file_lang: Option<&str>) -> bool {
        selector_admits_language(self.selector, file_lang) && self.paths.admits(path)
    }

    pub(crate) fn matches_node(&self, node: &IndexedNode, file_lang: Option<&str>) -> bool {
        node_matches_selector(
            self.selector,
            self.symbol_globs.as_ref(),
            &self.literal_symbols,
            node,
            file_lang,
            |path, lang| self.matches_file(path, lang),
        )
    }
}
