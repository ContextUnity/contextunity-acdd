//! Dependency-family architecture rule selectors compiled once per rule evaluation.

use crate::db::lint::catalog::membership::{PathMembership, SelectorPaths};
use acdd_lint::{ArchRuleSpec, ZoneSelector};
use std::collections::BTreeMap;

/// A dependency-family rule's `from` / `to` selectors and `owner_paths`, compiled once per rule evaluation.
pub(in crate::db::lint) struct RuleSelectors<'s> {
    pub(in crate::db::lint) from: Option<SelectorPaths<'s>>,
    pub(in crate::db::lint) to: Option<SelectorPaths<'s>>,
    pub(in crate::db::lint) owners: PathMembership,
}

impl<'s> RuleSelectors<'s> {
    pub(in crate::db::lint) fn new(
        spec: &'s ArchRuleSpec,
        zones: &BTreeMap<String, Vec<String>>,
    ) -> Self {
        let compile =
            |sel: &'s Option<ZoneSelector>| sel.as_ref().map(|sel| SelectorPaths::new(sel, zones));
        Self {
            from: compile(&spec.from),
            to: compile(&spec.to),
            owners: PathMembership::for_globs(&spec.owner_paths),
        }
    }
}
