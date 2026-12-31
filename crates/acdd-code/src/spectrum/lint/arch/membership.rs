//! Dependency-family architecture rule selectors compiled once per rule evaluation.

use crate::lint_contract::{ArchRuleSpec, ZoneSelector};
use crate::spectrum::lint::catalog::membership::{PathMembership, SelectorPaths};
use std::collections::BTreeMap;

/// A dependency-family rule's `from` / `to` selectors and `owner_paths`, compiled once per rule evaluation.
pub(crate) struct RuleSelectors<'s> {
    pub(crate) from: Option<SelectorPaths<'s>>,
    pub(crate) to: Option<SelectorPaths<'s>>,
    pub(crate) owners: PathMembership,
}

impl<'s> RuleSelectors<'s> {
    pub(crate) fn new(spec: &'s ArchRuleSpec, zones: &BTreeMap<String, Vec<String>>) -> Self {
        let compile =
            |sel: &'s Option<ZoneSelector>| sel.as_ref().map(|sel| SelectorPaths::new(sel, zones));
        Self {
            from: compile(&spec.from),
            to: compile(&spec.to),
            owners: PathMembership::for_globs(&spec.owner_paths),
        }
    }
}
