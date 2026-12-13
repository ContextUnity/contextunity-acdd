//! Embedded engine-emitted rule catalog entries derived from the built-in rule declarations.

use super::rules::RuleCatalogEntry;
use acdd_core::lint::{ArchRuleKind, ArchitectureConfig, BUILTIN_RULES};
use std::collections::BTreeSet;

/// Catalog entries of enabled engine-family built-in rules not already loaded.
pub(in crate::db::lint) fn builtin_engine_entries(
    arch: &ArchitectureConfig,
    seen_ids: &BTreeSet<String>,
) -> Vec<RuleCatalogEntry> {
    let engine_rules = BUILTIN_RULES
        .iter()
        .filter(|decl| decl.kind != ArchRuleKind::Builtin.as_str() && !seen_ids.contains(decl.id));
    let mut out = Vec::new();
    for decl in engine_rules {
        let rule = arch.settings.rule(decl.id);
        if !rule.enabled() {
            continue;
        }
        out.push(RuleCatalogEntry {
            id: decl.id.to_owned(),
            origin: "embedded",
            category: decl.category,
            kind: decl.kind.to_owned(),
            severity: rule.severity(),
            invariant: rule.invariant().map(str::to_owned),
            source: Some("<embedded>".to_owned()),
            selectors: None,
            description: Some(decl.description.to_owned()),
            fix: Some(decl.fix.to_owned()),
            settings: rule.effective(),
        });
    }
    out
}
