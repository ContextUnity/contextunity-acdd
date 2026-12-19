//! Embedded engine-emitted rule catalog entries derived from the built-in rule declarations.

use super::rules::RuleCatalogEntry;
use acdd_lint::{ArchitectureConfig, BuiltinRuleId, BuiltinRuleKind};
use std::collections::BTreeSet;

/// Catalog entries of enabled engine-family built-in rules not already loaded.
pub(in crate::db::lint) fn builtin_engine_entries(
    arch: &ArchitectureConfig,
    seen_ids: &BTreeSet<String>,
) -> Vec<RuleCatalogEntry> {
    let mut out = Vec::new();
    for &id in BuiltinRuleId::ALL {
        let decl = id.decl();
        let rule = arch.settings.rule(id);
        if decl.kind == BuiltinRuleKind::Builtin || seen_ids.contains(decl.id) || !rule.enabled() {
            continue;
        }
        out.push(RuleCatalogEntry {
            id: decl.id.to_owned(),
            origin: "embedded",
            category: decl.category,
            kind: decl.kind.to_string(),
            severity: rule.severity(),
            invariant: rule.invariant().map(str::to_owned),
            source: Some("<embedded>".to_owned()),
            selectors: None,
            description: Some(super::language_support::describe(decl.id, decl.description)),
            fix: Some(decl.fix.to_owned()),
            settings: rule.effective(),
        });
    }
    out
}
