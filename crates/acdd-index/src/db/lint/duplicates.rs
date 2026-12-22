//! Duplicate lint findings projected from the canonical duplicate scan in `db::traversal::duplicates`.

use super::types::{LintDiffContext, LintScope, LintViolation};
use crate::db::traversal::duplicates::{
    changed_candidates_vs_baseline, collect_symbol_duplicates, format_duplicate_suggestion,
    DuplicateLocation, DuplicateScanRequest, DuplicateThresholds, MatchType, ReuseHint,
    SymbolDuplicateReport,
};
use crate::languages::dependency_registry::DependencyRegistry;
use acdd_lint::{ArchitectureConfig, BuiltinRuleId, LintCategory, LintSeverity, RuleOption};
use anyhow::Result;
use rusqlite::Connection;
use std::collections::HashSet;
use std::path::Path;

fn package_root_of(path: &str) -> &str {
    if let Some(rest) = path.strip_prefix("crates/") {
        if let Some(end) = rest.find('/') {
            return &path[.."crates/".len() + end];
        }
        return path;
    }
    path.split('/').next().unwrap_or("")
}

fn format_reuse_hint_message(hint: &ReuseHint, cross_package: bool) -> String {
    let sig_note = if hint.owner_signature.is_empty() {
        String::new()
    } else {
        format!(" — `{}`", hint.owner_signature)
    };
    let label = if cross_package {
        "cross-package reuse_hint"
    } else {
        "reuse_hint"
    };
    format!(
        "{label} ({:.0}% similar): '{}' resembles '{}' at {}:{} ({} inbound callers){sig_note}",
        hint.similarity * 100.0,
        hint.probe_name,
        hint.owner_name,
        hint.owner_path,
        hint.owner_line,
        hint.inbound_callers,
    )
}

pub(in crate::db::lint) fn collect_duplicate_violations(
    conn: &Connection,
    scope: &LintScope,
    diff: Option<&LintDiffContext<'_>>,
    workspace_root: Option<&Path>,
    reuse_hints_only: bool,
    (thresholds, registry): (DuplicateThresholds, Option<&DependencyRegistry>),
    violations: &mut Vec<LintViolation>,
) -> Result<Vec<String>> {
    let sql_scope = scope.exact_prefix().unwrap_or("");
    let explicit_diff = diff.filter(|d| !d.diff_paths.is_empty());
    let probe_paths = explicit_diff
        .map(|d| d.diff_paths)
        .or_else(|| (!scope.paths.is_empty()).then_some(scope.paths.as_slice()));
    let scan = |tests_only| {
        let request = DuplicateScanRequest {
            scope: sql_scope,
            probe_paths,
            thresholds,
            tests_only,
            registry,
        };
        collect_symbol_duplicates(conn, &request)
    };
    let report = scan(false)?;
    if !reuse_hints_only {
        let project = |report: &SymbolDuplicateReport, out: &mut Vec<LintViolation>| {
            project_groups(report, scope, diff, workspace_root, out);
        };
        project(&report, violations);
        // The test-role pool pairs tests only with tests; findings the scope pass already reported stay single.
        let mut test_pool = Vec::new();
        project(&scan(true)?, &mut test_pool);
        let key = |v: &LintViolation| (v.rule_id.clone(), v.path.clone(), v.line);
        let seen: HashSet<_> = violations.iter().map(key).collect();
        violations.extend(test_pool.into_iter().filter(|v| !seen.contains(&key(v))));
    }
    let mut diff_reuse_hints = Vec::new();
    for hint in &report.reuse_hints {
        let cross_package = package_root_of(&hint.probe_path) != package_root_of(&hint.owner_path);
        let message = format_reuse_hint_message(hint, cross_package);
        if explicit_diff.is_some() {
            diff_reuse_hints.push(format!(
                "[xray.reuse_hint] {}:{}: {message}",
                hint.probe_path, hint.probe_line
            ));
        }
        let suggestion = if cross_package {
            format!(
                "Consider reusing '{}' from '{}' ({}:{}) instead of duplicating across packages.",
                hint.owner_name,
                package_root_of(&hint.owner_path),
                hint.owner_path,
                hint.owner_line
            )
        } else {
            format!(
                "Consider reusing '{}' ({}:{}) instead of re-implementing.",
                hint.owner_name, hint.owner_path, hint.owner_line
            )
        };
        violations.push(LintViolation {
            category: LintCategory::Duplicates,
            rule_id: LintViolation::static_rule_id(BuiltinRuleId::DuplicatesReuseHint.as_str()),
            severity: LintSeverity::Warn,
            path: hint.probe_path.clone(),
            line: Some(hint.probe_line),
            column: None,
            message,
            invariant: None,
            rule_source: None,
            symbol: Some(hint.probe_name.clone()),
            target: Some(hint.owner_path.clone()),
            suggestion: Some(suggestion.clone()),
            fix: Some(suggestion),
            escalated: false,
            ..Default::default()
        });
    }
    Ok(diff_reuse_hints)
}

/// Projects the clone groups of `report` that touch `scope` into lint findings; members changed in the diff escalate.
fn project_groups(
    report: &SymbolDuplicateReport,
    scope: &LintScope,
    diff: Option<&LintDiffContext<'_>>,
    workspace_root: Option<&Path>,
    violations: &mut Vec<LintViolation>,
) {
    let explicit_diff = diff.filter(|d| !d.diff_paths.is_empty());
    let changed_members: HashSet<usize> = match explicit_diff {
        Some(d) => changed_candidates_vs_baseline(
            report,
            d.diff_paths,
            d.baseline_ref.unwrap_or("HEAD"),
            workspace_root,
        ),
        None => HashSet::new(),
    };
    for g in &report.groups {
        let rep = &report.candidates[g.rep_idx];
        let loc_paths: Vec<&str> = g
            .locations
            .iter()
            .map(|l| report.candidates[l.candidate_idx].path.as_str())
            .collect();
        let any_in_scope = loc_paths.iter().any(|p| scope.in_scope(p));
        if !any_in_scope {
            continue;
        }
        let first_loc = g
            .locations
            .iter()
            .copied()
            .find(|l| scope.in_scope(&report.candidates[l.candidate_idx].path))
            .or_else(|| g.locations.first().copied())
            .unwrap_or(DuplicateLocation {
                candidate_idx: g.rep_idx,
                line: rep.line,
                end_line: rep.end_line,
            });
        let first_path = &report.candidates[first_loc.candidate_idx].path;
        let suggestion = format_duplicate_suggestion(&rep.name, &report.candidates, &g.locations);
        let has_changed_member = explicit_diff.is_some()
            && g.locations
                .iter()
                .any(|l| changed_members.contains(&l.candidate_idx));
        let escalated =
            has_changed_member && matches!(g.match_type, MatchType::Exact | MatchType::Similar);
        violations.push(LintViolation {
            category: LintCategory::Duplicates,
            rule_id: LintViolation::static_rule_id(match_rule_id(g.match_type).as_str()),
            severity: if escalated {
                LintSeverity::Error
            } else {
                LintSeverity::Warn
            },
            path: first_path.clone(),
            line: Some(first_loc.line),
            column: None,
            message: format!(
                "{} duplicate of '{}' ({} lines across {} locations)",
                g.match_type.as_str(),
                rep.name,
                g.line_count,
                g.locations.len()
            ),
            invariant: None,
            rule_source: None,
            symbol: Some(rep.name.clone()),
            target: None,
            suggestion: Some(suggestion),
            fix: None,
            escalated,
            duplicated_lines: Some(g.duplicated_lines),
            ..Default::default()
        });
    }
}

pub(super) const fn match_rule_id(match_type: MatchType) -> BuiltinRuleId {
    match match_type {
        MatchType::Exact => BuiltinRuleId::DuplicatesExact,
        MatchType::Block => BuiltinRuleId::DuplicatesBlock,
        MatchType::Similar => BuiltinRuleId::DuplicatesSimilar,
    }
}

/// `duplicates.signature_homonym`: free functions sharing the same name and non-empty parameter list across files.
pub(in crate::db::lint) fn collect_signature_homonym_violations(
    conn: &Connection,
    index: &mut super::types::LintIndexData,
    cfg: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    use super::design_depth::common::{
        is_conventional_callable, is_node_excluded, is_source_language, push_violation,
    };
    use super::design_depth::universal::load_callable_sig_info;
    use crate::models::tags::EdgeKind;
    use std::collections::BTreeMap;

    index.ensure_nodes(conn)?;
    index.ensure_edges(conn)?;
    let nodes = index.nodes.as_ref().expect("nodes initialized");
    let edges = index.edges.as_deref().expect("edges initialized");
    let trait_members: HashSet<i64> = edges
        .iter()
        .filter(|e| {
            e.kind == EdgeKind::Contains
                && nodes.get(&e.src_hash).is_some_and(|owner| {
                    owner.impl_trait.is_some()
                        || matches!(owner.kind.as_str(), "trait" | "interface")
                })
        })
        .map(|e| e.dst_hash)
        .collect();
    type SignatureGroups = BTreeMap<(String, Vec<String>), BTreeMap<String, (usize, String)>>;
    let sig_info = load_callable_sig_info(conn);
    let mut groups: SignatureGroups = BTreeMap::new();
    for node in nodes.values() {
        if node.kind != "function"
            || node.is_test
            || node.generated
            || node.impl_trait.is_some()
            || node.receiver_type.is_some()
            || trait_members.contains(&node.hash)
            || is_node_excluded(index, node)
            || is_conventional_callable(node, sig_info.get(&node.hash))
            || !index
                .file_language(&node.path)
                .is_some_and(is_source_language)
        {
            continue;
        }
        let params: Vec<String> = node.params.iter().map(|p| p.trim().to_owned()).collect();
        if params.is_empty() || params.iter().any(String::is_empty) {
            continue;
        }
        groups
            .entry((node.name.clone(), params))
            .or_default()
            .entry(node.path.clone())
            .or_insert_with(|| (node.line, node.id.clone()));
    }
    let fix = BuiltinRuleId::DuplicatesSignatureHomonym.decl().fix;
    for ((name, params), by_path) in groups {
        if by_path.len() < 2 {
            continue;
        }
        let sig = format!("{name}({})", params.join(", "));
        for (path, (line, id)) in &by_path {
            if !index.scope.in_scope(path) {
                continue;
            }
            let peer = by_path.keys().find(|p| *p != path).cloned();
            let message = format!(
                "free function `{sig}` is also defined in `{}`",
                peer.as_deref().unwrap_or("")
            );
            push_violation(
                violations,
                cfg,
                BuiltinRuleId::DuplicatesSignatureHomonym,
                (path.clone(), Some(*line), Some(id.clone()), peer),
                message,
                fix,
            );
        }
    }
    Ok(())
}

/// Effective duplicate thresholds after applying the repository's lint `settings:`.
pub(crate) fn duplicate_thresholds(arch: &ArchitectureConfig) -> DuplicateThresholds {
    let similar = arch.settings.rule(BuiltinRuleId::DuplicatesSimilar);
    DuplicateThresholds {
        min_lines: similar.limit(RuleOption::MinLines),
        similar_percent: similar.limit(RuleOption::MinSimilarPercent),
        hint_percent: arch
            .settings
            .rule(BuiltinRuleId::DuplicatesReuseHint)
            .limit(RuleOption::MinSimilarPercent),
    }
}

#[cfg(test)]
#[test]
fn index_complexity_default_matches_lint_rule_default() {
    let limit = crate::db::analyze::file_domains::cognitive_complexity_limit;
    assert_eq!(limit(Some(&ArchitectureConfig::default())), limit(None));
}
