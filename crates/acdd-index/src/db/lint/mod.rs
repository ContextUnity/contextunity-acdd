//! Unified language-agnostic architectural, graph hygiene, syntax, and documentation lint engine.

pub mod allow;
mod arch;
mod ast_pattern;
mod catalog;
mod heuristics;
mod hygiene;

mod design_depth;
mod docs_catalog;
mod docs_lint;
mod duplicates;
pub mod edit_pulse;

pub mod eval;

mod syntax;
mod types;

use super::paging;
use acdd_core::lint::{
    ArchRuleKind, ArchitectureConfig, BuiltinRuleId, LintCategory, LintSeverity,
};
use acdd_core::response::QueryOptions;
use anyhow::Result;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashSet};
use std::path::Path;

pub use catalog::rules::{
    collect_unmatched_rule_selector_warnings, enforced_invariant_ids, rule_catalog,
};
pub(crate) use catalog::rules::{
    load_validated_architecture_and_rules, selector_matches_file, ValidatedArchitectureRules,
};
pub use docs_catalog::collect_doc_catalog_errors;
pub(crate) use docs_lint::document_diagnostics_paged;
pub use duplicates::LintDiffContext;
pub(crate) use duplicates::{
    collect_file_duplicates, collect_symbol_duplicates, format_duplicate_suggestion,
    DuplicateScanRequest,
};
pub use edit_pulse::{evaluate_edit_pulse, EditPulseRequest};
pub use eval::{eval_rules, RuleEvalRequest};
pub(crate) use hygiene::dead_tails::{collect_dead_tails, DeadTailsNode};
pub use syntax::syntax_paged;
use types::{ArchSourceProvider, LintIndexData, LintScope, LintViolation};

/// Request parameters for [`run_lint_with_diff`].
pub struct LintRequest<'a> {
    pub target: Option<&'a str>,
    pub paths: Option<&'a [String]>,
    pub categories: Option<&'a [LintCategory]>,
    pub rule_ids: Option<&'a [String]>,
    pub minimum_severity: Option<LintSeverity>,
    pub architecture: Option<&'a ArchitectureConfig>,
    pub workspace_root: Option<&'a Path>,
    pub page: &'a QueryOptions,
}

/// Executes the unified lint engine with explicit candidate diff provenance.
pub fn run_lint_with_diff(
    conn: &Connection,
    request: &LintRequest<'_>,
    diff: Option<&LintDiffContext<'_>>,
) -> Result<Value> {
    let generation = paging::generation(conn, request.page)?;
    let scope = LintScope::from_request(conn, request.target, request.paths)?;
    let categories = resolve_categories(request.categories);
    let minimum_severity = request.minimum_severity.unwrap_or(LintSeverity::Warn);
    let arch_cfg = catalog::rules::resolve_architecture(conn, request.architecture)?;
    let mut index = LintIndexData::load_base(conn, scope)?;

    let mut violations: Vec<LintViolation> = Vec::new();
    let need_rules =
        categories.contains(&LintCategory::Arch) || categories.contains(&LintCategory::Docs);
    let loaded_rules = if need_rules {
        let mut loaded = catalog::rules::load_all_rules(conn, arch_cfg.as_ref())?;
        for v in loaded.violations.drain(..) {
            if categories.contains(&v.category) && index.scope.in_scope(&v.path) {
                violations.push(v);
            }
        }
        loaded.rules
    } else {
        Vec::new()
    };

    let active_rules: Vec<&catalog::rules::LoadedRule> = loaded_rules
        .iter()
        .filter(|r| {
            request
                .rule_ids
                .is_none_or(|ids| ids.is_empty() || ids.iter().any(|id| id == &r.spec.id))
        })
        .collect();

    let need_doc_findings = categories.contains(&LintCategory::Docs)
        || (categories.contains(&LintCategory::Arch)
            && active_rules
                .iter()
                .any(|r| r.spec.kind == ArchRuleKind::DocIntegrity));
    let scoped_doc_findings = if need_doc_findings {
        let enforced = catalog::rules::enforced_set_from_rules(arch_cfg.as_ref(), &loaded_rules);
        docs_lint::collect_scoped_doc_findings(conn, &index, &enforced, request.workspace_root)?
    } else {
        Vec::new()
    };

    let doc_integrity_covered = if categories.contains(&LintCategory::Arch) {
        let covered = arch::evaluate_arch_rules(
            conn,
            &mut index,
            arch_cfg.as_ref(),
            &active_rules,
            &scoped_doc_findings,
            ArchSourceProvider::Disk(request.workspace_root),
            &mut violations,
        )?;
        design_depth::collect_design_depth_violations(
            conn,
            &mut index,
            arch_cfg.as_ref(),
            &mut violations,
        )?;
        covered
    } else {
        HashSet::new()
    };
    if categories.contains(&LintCategory::Docs) {
        docs_lint::evaluate_docs_lint(
            &scoped_doc_findings,
            &doc_integrity_covered,
            &mut violations,
        );
    }
    if categories.contains(&LintCategory::Syntax) {
        syntax::collect_syntax_violations(
            conn,
            &index,
            arch_cfg.as_ref(),
            request.workspace_root,
            diff,
            &mut violations,
        )?;
    }
    heuristics::collect_heuristic_violations(
        conn,
        &mut index,
        arch_cfg.as_ref(),
        &categories,
        request.rule_ids,
        ArchSourceProvider::Disk(request.workspace_root),
        &mut violations,
    )?;
    let run_dups = categories.contains(&LintCategory::Duplicates);
    let run_diff_reuse_hints =
        !run_dups && request.categories.is_none() && diff.is_some_and(|d| !d.diff_paths.is_empty());
    let mut diff_reuse_hints: Vec<String> = Vec::new();
    if run_dups || run_diff_reuse_hints {
        diff_reuse_hints = duplicates::collect_duplicate_violations(
            conn,
            &index.scope,
            diff,
            request.workspace_root,
            !run_dups,
            &mut violations,
        )?;
    }
    if categories.contains(&LintCategory::DeadTails) {
        let deferred_public_seams = diff.map_or(&[][..], |d| d.deferred_public_seams);
        hygiene::dead_tails::collect_dead_tails_violations(
            conn,
            &index.scope,
            request.workspace_root,
            arch_cfg
                .settings
                .rule(BuiltinRuleId::DeadTailsUnusedPublicApi)
                .enabled(),
            deferred_public_seams,
            &mut violations,
        )?;
    }
    if categories.contains(&LintCategory::Cycles) {
        hygiene::cycles::collect_cycle_violations(conn, &index.scope, &mut violations)?;
    }

    apply_builtin_settings(arch_cfg.as_ref(), &mut violations);
    violations.retain(|v| !index.scope.is_excluded_linked_workspace(&v.path));
    if request.paths.is_some() {
        violations.retain(|v| index.scope.in_scope(&v.path));
    }
    if let Some(rule_ids) = request.rule_ids.filter(|ids| !ids.is_empty()) {
        violations.retain(|v| rule_ids.iter().any(|id| id == &v.rule_id));
    }
    violations.retain(|v| v.severity.meets_threshold(minimum_severity));
    violations.sort_by(|a, b| {
        b.severity
            .cmp(&a.severity)
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.line.unwrap_or(0).cmp(&b.line.unwrap_or(0)))
            .then_with(|| a.column.cmp(&b.column))
            .then_with(|| a.rule_id.cmp(&b.rule_id))
            .then_with(|| a.message.cmp(&b.message))
            .then_with(|| a.symbol.cmp(&b.symbol))
            .then_with(|| a.category.cmp(&b.category))
    });
    violations.dedup();

    let bypass_allow = diff.is_some_and(|d| d.bypass_allow);
    let custom_allow_path = diff.and_then(|d| d.custom_allow_path);
    let suppressed = if bypass_allow {
        0
    } else {
        request
            .workspace_root
            .and_then(|r| allow::load_allow_file(r, custom_allow_path).transpose())
            .transpose()?
            .map_or(0, |allow_file| {
                allow::filter_violations(&mut violations, &allow_file)
            })
    };

    let mut errors = 0usize;
    let mut warnings = 0usize;
    let mut by_category = Map::new();
    for cat in &categories {
        by_category.insert(cat.as_str().to_owned(), json!(0));
    }
    for v in &violations {
        match v.severity {
            LintSeverity::Error => errors += 1,
            LintSeverity::Warn => warnings += 1,
        }
        let key = v.category.as_str();
        let next = by_category.get(key).and_then(Value::as_u64).unwrap_or(0) + 1;
        by_category.insert(key.to_owned(), json!(next));
    }

    let total = violations.len();
    let start = request.page.offset.min(total);
    let end = start.saturating_add(request.page.limit).min(total);
    let paged_items: Vec<Value> = violations[start..end]
        .iter()
        .map(serde_json::to_value)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let page = paging::value(paged_items, total, request.page, &generation);

    let mut response = json!({
        "mode": "lint",
        "target": request.target.unwrap_or(""),
        "categories": categories.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
        "minimum_severity": minimum_severity.as_str(),
        "summary": {
            "total": total,
            "errors": errors,
            "warnings": warnings,
            "rules_evaluated": active_rules.len(),
            "by_category": Value::Object(by_category),
        },
        "items": page["items"],
        "total": page["total"],
        "offset": page["offset"],
        "limit": page["limit"],
        "has_more": page["has_more"],
        "next_offset": page["next_offset"],
        "generation": page["generation"],
    });
    if suppressed > 0 {
        response["summary"]["suppressed"] = json!(suppressed);
    }
    if !diff_reuse_hints.is_empty() {
        response["diff_reuse_hints"] = json!(diff_reuse_hints);
    }
    Ok(response)
}

/// Apply `settings:` overrides to built-in findings: drop disabled rules and replace the severity and invariant
/// of findings that carry the declared default (escalated findings such as ratchet errors keep their severity).
fn apply_builtin_settings(arch: &ArchitectureConfig, violations: &mut Vec<LintViolation>) {
    violations.retain_mut(|v| {
        let Ok(id) = v.rule_id.parse::<BuiltinRuleId>() else {
            return true;
        };
        let (decl, rule) = (id.decl(), arch.settings.rule(id));
        if v.severity == decl.severity {
            v.severity = rule.severity();
        }
        if let Some(inv) = arch
            .settings
            .get(decl.id)
            .and_then(|o| o.common.invariant.as_deref())
        {
            v.invariant = Some(inv.to_owned());
        }
        rule.enabled()
    });
}

fn resolve_categories(requested: Option<&[LintCategory]>) -> Vec<LintCategory> {
    let source = requested
        .filter(|cats| !cats.is_empty())
        .unwrap_or(&LintCategory::DEFAULT_VERIFY);
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(source.len());
    for &cat in source {
        if seen.insert(cat) {
            out.push(cat);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::commitments::{write_metadata, MetadataKey};
    use acdd_core::config::LinkedWorkspace;
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    fn test_conn_with_linked_workspaces(workspaces: &[LinkedWorkspace]) -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE metadata (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE files (path TEXT PRIMARY KEY);",
        )
        .unwrap();
        write_metadata(
            &conn,
            MetadataKey::AdapterLinkedWorkspaces,
            &serde_json::to_string(workspaces).unwrap(),
        )
        .unwrap();
        conn
    }

    #[test]
    fn lint_scope_excludes_linked_workspaces_unless_lint_true() {
        let workspaces = vec![
            LinkedWorkspace {
                name: "readonly_dep".to_owned(),
                path: PathBuf::from("/tmp/readonly_dep"),
                roots: vec![],
                ignored_names: BTreeSet::new(),
                lint: false,
            },
            LinkedWorkspace {
                name: "linted_dep".to_owned(),
                path: PathBuf::from("/tmp/linted_dep"),
                roots: vec![],
                ignored_names: BTreeSet::new(),
                lint: true,
            },
        ];
        let conn = test_conn_with_linked_workspaces(&workspaces);
        let scope = LintScope::from_request(&conn, None, None).unwrap();

        assert!(scope.in_scope("docs/README.md"));
        assert!(!scope.in_scope("[readonly_dep]/docs/README.md"));
        assert!(scope.is_excluded_linked_workspace("[readonly_dep]/docs/README.md"));
        assert!(scope.in_scope("[linted_dep]/docs/README.md"));
        assert!(!scope.is_excluded_linked_workspace("[linted_dep]/docs/README.md"));
    }
}
