//! Unified language-agnostic architectural, graph hygiene, syntax, and documentation lint engine.

pub mod allow;
mod arch;
mod cycles;
mod dead_tails;
mod design_depth;
mod docs_lint;
mod duplicates;
pub mod edit_pulse;
pub mod eval;
mod rules;
mod syntax;
mod types;
mod unused_public_api;
mod unused_public_api_emit;

use super::paging;
use acdd_core::lint::{ArchRuleKind, ArchitectureConfig, LintCategory, LintSeverity};
use acdd_core::response::QueryOptions;
use anyhow::Result;
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashSet};
use std::path::Path;

pub(crate) use dead_tails::{collect_dead_tails, DeadTailsNode};
pub use docs_lint::collect_doc_catalog_errors;
pub(crate) use docs_lint::document_diagnostics_paged;
pub use duplicates::LintDiffContext;
pub(crate) use duplicates::{
    collect_file_duplicates, collect_symbol_duplicates, format_duplicate_suggestion,
    DuplicateScanRequest,
};
pub use edit_pulse::{evaluate_edit_pulse, EditPulseRequest};
pub use eval::{eval_rules, RuleEvalRequest};
pub use rules::{collect_unmatched_rule_selector_warnings, enforced_invariant_ids, rule_catalog};
pub(crate) use rules::{
    load_validated_architecture_and_rules, selector_matches_file, ValidatedArchitectureRules,
};
pub use syntax::syntax_paged;
use types::{ArchSourceProvider, LintIndexData, LintScope, LintViolation};

/// Request parameters for [`run_lint`].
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

/// Executes the unified language-agnostic lint engine across requested categories.
pub fn run_lint(conn: &Connection, request: &LintRequest<'_>) -> Result<Value> {
    run_lint_with_diff(conn, request, None)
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
    let arch_cfg = rules::resolve_architecture(conn, request.architecture)?;
    let mut index = LintIndexData::load_base(conn, scope)?;

    let mut violations: Vec<LintViolation> = Vec::new();
    let need_rules =
        categories.contains(&LintCategory::Arch) || categories.contains(&LintCategory::Docs);
    let loaded_rules = if need_rules {
        let mut loaded = rules::load_all_rules(conn, arch_cfg.as_ref())?;
        for v in loaded.violations.drain(..) {
            if categories.contains(&v.category) && index.scope.in_scope(&v.path) {
                violations.push(v);
            }
        }
        loaded.rules
    } else {
        Vec::new()
    };

    let active_rules: Vec<&rules::LoadedRule> = loaded_rules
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
        let mut enforced = docs_lint::enforced_set_from_rules(&loaded_rules);
        if let Some(inv) = arch_cfg.complexity.invariant.as_deref() {
            let trimmed = inv.trim();
            if !trimmed.is_empty() {
                enforced.insert(trimmed.to_owned());
            }
        }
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
            &arch_cfg.design_depth,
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
            &arch_cfg.complexity,
            request.workspace_root,
            diff.and_then(|d| d.baseline_ref),
            &mut violations,
        )?;
        if let (Some(d), Some(root)) = (
            diff.filter(|d| !d.diff_paths.is_empty()),
            request.workspace_root,
        ) {
            collect_weakened_assertion_violations(&index, d, root, &mut violations);
        }
    }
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
        dead_tails::collect_dead_tails_violations(
            conn,
            &index.scope,
            request.workspace_root,
            arch_cfg.unused_public_api,
            deferred_public_seams,
            &mut violations,
        )?;
    }
    if categories.contains(&LintCategory::Cycles) {
        cycles::collect_cycle_violations(conn, &index.scope, &mut violations)?;
    }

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

#[derive(Default)]
struct AssertionStats {
    total: usize,
    strict: usize,
    skips: usize,
    line: Option<usize>,
}

const SKIP_TOKENS: &[&str] = &["@pytest.mark.skip", "@unittest.skip", ".skip(", "t.Skip("];
const STRICT_ASSERT_TOKENS: &[&str] = &[
    "assert_eq!",
    "assert_ne!",
    "assert_matches!",
    "debug_assert_eq!",
    "debug_assert_ne!",
    "assertEqual",
    "assertNotEqual",
    "toEqual(",
    "toStrictEqual(",
    "toBe(",
    "require.Equal",
    "assert.Equal",
];
const ASSERT_TOKENS: &[&str] = &[
    "assert!",
    "debug_assert!",
    "expect(",
    "assertTrue",
    "assertFalse",
    "assertRaises",
    "self.assert",
    "pytest.raises",
    "assert ",
    "assert.",
    "require.",
    "t.Error",
    "t.Fatal",
    "should.",
];

impl AssertionStats {
    fn from_source(src: &str) -> Self {
        let mut stats = Self::default();
        for (idx, raw) in src.lines().enumerate() {
            let line_no = idx + 1;
            let trimmed = raw.trim();
            if trimmed.is_empty()
                || ["//", "#", "/*", "*", "--"]
                    .iter()
                    .any(|p| trimmed.starts_with(p))
            {
                if trimmed.starts_with("#[ignore") {
                    stats.skips += 1;
                    stats.line.get_or_insert(line_no);
                }
                continue;
            }
            if SKIP_TOKENS.iter().any(|t| trimmed.contains(t)) {
                stats.skips += 1;
                stats.line.get_or_insert(line_no);
            }
            let is_strict = STRICT_ASSERT_TOKENS.iter().any(|t| trimmed.contains(t));
            if is_strict {
                stats.strict += 1;
                stats.line.get_or_insert(line_no);
            }
            if is_strict || ASSERT_TOKENS.iter().any(|t| trimmed.contains(t)) {
                stats.total += 1;
                stats.line.get_or_insert(line_no);
            }
        }
        stats
    }
}

fn collect_weakened_assertion_violations(
    index: &LintIndexData,
    diff: &LintDiffContext<'_>,
    root: &Path,
    violations: &mut Vec<LintViolation>,
) {
    let baseline = diff.baseline_ref.unwrap_or("HEAD");
    let mut test_files: Vec<&str> = Vec::new();
    for rel in diff.diff_paths {
        let is_test = index.is_file_test(rel) || crate::models::is_test(rel);
        if !is_test {
            continue;
        }
        if acdd_core::fs::checked_child(root, Path::new(rel)).is_ok_and(|abs| abs.is_file()) {
            test_files.push(rel.as_str());
        }
    }
    if test_files.is_empty() {
        return;
    }
    let pairs: Vec<(&str, &str)> = test_files.iter().map(|rel| (baseline, *rel)).collect();
    let Ok(blobs) = acdd_core::git::read_git_blobs_at_paths_batch(root, &pairs) else {
        return;
    };
    for (rel, blob_res) in test_files.into_iter().zip(blobs) {
        let Ok(Some(baseline_src)) = blob_res else {
            continue;
        };
        let Ok(current_src) = acdd_core::fs::read_confined_utf8(root, Path::new(rel)) else {
            continue;
        };
        let base = AssertionStats::from_source(&baseline_src);
        let curr = AssertionStats::from_source(&current_src);
        let mut reasons = Vec::new();
        if curr.total < base.total {
            reasons.push(format!("assertions {} -> {}", base.total, curr.total));
        }
        if curr.strict < base.strict {
            reasons.push(format!(
                "strict assertions {} -> {}",
                base.strict, curr.strict
            ));
        }
        if curr.skips > base.skips {
            reasons.push(format!("skip markers {} -> {}", base.skips, curr.skips));
        }
        if reasons.is_empty() {
            continue;
        }
        let line = curr
            .line
            .filter(|_| curr.skips > base.skips)
            .or(base.line)
            .unwrap_or(1);
        violations.push(LintViolation {
            category: LintCategory::Syntax,
            rule_id: "syntax.weakened_assertion".to_owned(),
            severity: LintSeverity::Warn,
            path: rel.to_owned(),
            line: Some(line),
            message: format!(
                "test assertions weakened vs {baseline} ({})",
                reasons.join(", ")
            ),
            invariant: Some("INV-DIFF-SCOPED-LINT".to_owned()),
            rule_source: None,
            symbol: None,
            target: None,
            suggestion: Some(
                "Restore the removed or relaxed assertion unless the contract intentionally changed."
                    .to_owned(),
            ),
            fix: Some(
                "Restore removed/relaxed assertions or remove added skip/ignore markers."
                    .to_owned(),
            ),
        });
    }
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
