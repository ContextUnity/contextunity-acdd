//! Embedded engine-emitted rule catalog entries (syntax, duplicates, dead_tails, cycles, docs).

use super::rules::RuleCatalogEntry;
use acdd_core::lint::{ArchitectureConfig, LintCategory, LintSeverity};
use std::collections::BTreeSet;

fn is_engine_rule_enabled(arch: &ArchitectureConfig, id: &str) -> bool {
    if !arch.is_builtin_rule_enabled(id) {
        return false;
    }
    match id {
        "syntax.file_prod_lines_exceeded" => arch.complexity.max_file_prod_lines.is_some(),
        "dead_tails.unused_public_api" => arch.unused_public_api,
        _ => true,
    }
}

pub(in crate::db::lint) fn builtin_engine_entries(
    arch: &ArchitectureConfig,
    seen_ids: &BTreeSet<String>,
    disabled: &mut Vec<String>,
) -> Vec<RuleCatalogEntry> {
    let cx_sev = arch.complexity.severity;
    let cx_inv = arch.complexity.invariant.as_deref();
    type BuiltinEngineSpec<'a> = (
        &'static str,
        LintCategory,
        &'static str,
        LintSeverity,
        Option<&'a str>,
        &'static str,
        &'static str,
    );
    let specs: [BuiltinEngineSpec<'_>; 22] = [
        ("syntax.parse", LintCategory::Syntax, "builtin_syntax", LintSeverity::Error, None,
         "Tree-sitter parse error in admitted source file.",
         "Fix the syntax error at the reported line and column."),
        ("syntax.fact_budget_exceeded", LintCategory::Syntax, "builtin_syntax", cx_sev, cx_inv,
         "Callable exceeds ValueFlow extraction fact budget.",
         "Split the oversized function into smaller cohesive helpers."),
        ("syntax.intra_crate_type_homonym", LintCategory::Syntax, "builtin_syntax", cx_sev, cx_inv,
         "Duplicate nominal type name within the same crate/module scope.",
         "Rename or consolidate duplicate type definitions."),
        ("syntax.file_prod_lines_exceeded", LintCategory::Syntax, "builtin_syntax", cx_sev, cx_inv,
         "File exceeds configured production line ratchet.",
         "Split the file along domain seams."),
        ("syntax.weakened_assertion", LintCategory::Syntax, "builtin_diff", LintSeverity::Warn, Some("INV-DIFF-SCOPED-LINT"),
         "Changed test file removed, relaxed, or skipped assertions vs diff baseline.",
         "Restore removed/relaxed assertions or remove added skip/ignore markers."),
        ("duplicates.exact", LintCategory::Duplicates, "builtin_duplicates", LintSeverity::Warn, Some("INV-NO-DEAD-CODE-SHIMS"),
         "Identical normalized AST statement clone across symbols or files (error when a group member changed in the diff scope).",
         "Extract a shared canonical helper or parameterize the differences."),
        ("duplicates.block", LintCategory::Duplicates, "builtin_duplicates", LintSeverity::Warn, Some("INV-NO-DEAD-CODE-SHIMS"),
         "Shared contiguous statement block clone across symbols or files.",
         "Extract a shared canonical helper or parameterize the differences."),
        ("duplicates.similar", LintCategory::Duplicates, "builtin_duplicates", LintSeverity::Warn, Some("INV-NO-DEAD-CODE-SHIMS"),
         "Near-identical asymmetric AST statement clone across symbols or files (error when a group member changed in the diff scope).",
         "Extract a shared canonical helper or parameterize the differences."),
        ("duplicates.reuse_hint", LintCategory::Duplicates, "builtin_duplicates", LintSeverity::Warn, None,
         "Cross-package semantic duplicate reuse hint in diff scope.",
         "Reuse the existing canonical owner instead of reimplementing."),
        ("dead_tails.unreachable", LintCategory::DeadTails, "builtin_graph", LintSeverity::Warn, Some("INV-NO-DEAD-CODE-SHIMS"),
         "Production callable is unreachable from entrypoints, exports, framework subclass_entrypoints, or planned_seams.",
         "Remove the unreachable callable or wire it from a live entrypoint, export, or status: planned spec."),
        ("dead_tails.phantom_tested", LintCategory::DeadTails, "builtin_graph", LintSeverity::Warn, Some("INV-NO-DEAD-CODE-SHIMS"),
         "Production callable is reachable only from tests.",
         "Remove the test-only production callable or connect it to a production caller."),
        ("dead_tails.dangling_call", LintCategory::DeadTails, "builtin_graph", LintSeverity::Error, Some("INV-NO-DEAD-CODE-SHIMS"),
         "Unresolved internal reference or call.",
         "Fix the unresolved internal reference or declare the missing target."),
        ("dead_tails.unused_public_api", LintCategory::DeadTails, "builtin_graph", LintSeverity::Error, Some("INV-NO-DEAD-CODE-SHIMS"),
         "Unused or test-only public export or item.",
         "Remove or narrow visibility of the unused public item, or defer it via planned_seams."),
        ("cycles.scc", LintCategory::Cycles, "builtin_cycles", LintSeverity::Warn, None,
         "Strongly connected call or import cycle across modules.",
         "Break the dependency cycle by inverting or extracting a shared leaf module."),
        ("docs.stored_error", LintCategory::Docs, "builtin_docs", LintSeverity::Error, None,
         "Indexing error stored for a non-archive Markdown/MDX document.",
         "Fix the document frontmatter or markup that failed to index."),
        ("docs.broken_symbol_claim", LintCategory::Docs, "builtin_docs", LintSeverity::Error, None,
         "Code claim resolves to no indexed declaration in its target file.",
         "Correct the symbol name or link target, or remove the stale claim."),
        ("docs.stale_symbol_range", LintCategory::Docs, "builtin_docs", LintSeverity::Warn, None,
         "Symbol claim line range no longer matches the indexed declaration.",
         "Refresh or drop the `#L<start>-L<end>` range on the symbol link."),
        ("docs.duplicate_invariant", LintCategory::Docs, "builtin_docs", LintSeverity::Error, None,
         "Invariant ID declared in more than one document.",
         "Keep one canonical `INV-*` declaration and reference it elsewhere."),
        ("docs.orphan_invariant", LintCategory::Docs, "builtin_docs", LintSeverity::Warn, None,
         "Invariant has no verified `governs` link or enforcing `acdd-rule`.",
         "Link a verified symbol to the invariant or add an enforcing `acdd-rule` block."),
        ("docs.invalid_arch_rule", LintCategory::Docs, "builtin_docs", LintSeverity::Error, None,
         "`acdd-rule` block fails ArchRuleSpec validation.",
         "Fix the `acdd-rule` YAML so it satisfies the ArchRuleSpec schema."),
        ("docs.duplicate_rule_id", LintCategory::Docs, "builtin_docs", LintSeverity::Error, None,
         "`acdd-rule` ID is already declared by another rule.",
         "Rename the rule to a unique ID or remove the duplicate declaration."),
        ("docs.unused_arch_zone", LintCategory::Docs, "builtin_docs", LintSeverity::Warn, None,
         "Declared zone is referenced by no rule selector.",
         "Remove the unused zone or reference it from a rule's zones, from, or to."),
    ];
    let mut out = Vec::new();
    for (id, category, kind, severity, inv, desc, fix) in specs {
        if seen_ids.contains(id) {
            continue;
        }
        if !is_engine_rule_enabled(arch, id) {
            disabled.push(id.to_owned());
            continue;
        }
        out.push(RuleCatalogEntry {
            id: id.to_owned(),
            origin: "embedded",
            category,
            kind: kind.to_owned(),
            severity,
            invariant: inv.map(str::to_owned),
            source: "<embedded>".to_owned(),
            selectors: None,
            description: Some(desc.to_owned()),
            fix: Some(fix.to_owned()),
        });
    }
    out
}
