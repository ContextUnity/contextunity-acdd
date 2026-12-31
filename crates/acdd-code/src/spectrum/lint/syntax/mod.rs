use super::design_depth::common::is_source_language;
use super::types::{
    manifest_package_scope, ArchSourceProvider, LintIndexData, LintScope, LintViolation,
};
use crate::languages::dependency_registry::DependencyRegistry;
use crate::lint_contract::{
    ArchitectureConfig, BuiltinRuleId, LintCategory, LintSeverity, ResolvedRule, RuleOption,
};
use crate::models::details::NodeDetailKey;
use crate::store::lattice::LintLattice;
use crate::store::reader::selectors::path_bounds;
use crate::store::source::VerifiedSourceCache;
use acdd_core::response::QueryOptions;
use anyhow::{ensure, Result};
use node_scan::{for_each_node_in_scope, for_each_prod_node_with_detail_key};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

mod file_lines;
pub(crate) use cognitive::{
    changed_baseline_callables, cognitive_score, collect_cognitive_complexity_violations,
    credit_moves, is_callable, moved_key, CognitiveScores, Identity, MovedKey, MovedOrigin,
};
mod cognitive;
mod node_scan;
pub(crate) use file_lines::{collect_file_prod_lines_violations, typed_prod_max_end};

fn supported_language_profiles() -> Vec<&'static str> {
    crate::languages::profiles()
        .map(|profile| profile.id())
        .collect()
}

/// Returns stored Tree-sitter syntax diagnostics for compiled language profiles.
pub fn syntax_paged(conn: &dyn LintLattice, target: &str, options: &QueryOptions) -> Result<Value> {
    let generation = conn.generation(options)?;
    let normalized = target.trim();
    let path = normalized.trim_end_matches('/');
    ensure!(
        !normalized.starts_with('/') && !path.split('/').any(|part| part == ".."),
        "lint target must be an indexed workspace-relative path or empty for the workspace"
    );
    let (prefix, end) = path_bounds(path);
    let profiles = supported_language_profiles();
    let profiles_json = serde_json::to_string(&profiles)?;
    let indexed_files =
        crate::store::lattice::LintLattice::lint_indexed_file_count(conn, path, &prefix, &end)?;
    ensure!(
        path.is_empty() || indexed_files > 0,
        "PATH_NOT_INDEXED: '{path}' was not found in the indexed inventory"
    );
    let source_files = crate::store::lattice::LintLattice::lint_supported_source_count(
        conn,
        path,
        &prefix,
        &end,
        &profiles_json,
    )?;
    ensure!(source_files > 0, "lint target has no indexed source files with a compiled language profile; excluded, unsupported, and documentation files are not syntax-checked");
    let languages: Vec<Value> = crate::store::lattice::LintLattice::lint_supported_language_counts(
        conn,
        path,
        &prefix,
        &end,
        &profiles_json,
        profiles.len(),
    )?
    .into_iter()
    .map(|(language, files)| {
        let scope = crate::languages::by_id(&language)
            .map_or("stored Tree-sitter syntax diagnostics", |profile| {
                profile.diagnostic_scope()
            });
        json!({ "language": language, "files": files, "diagnostic_scope": scope })
    })
    .collect();
    let diagnostics = crate::store::lattice::LintLattice::lint_syntax_diagnostics_page(
        conn,
        path,
        &prefix,
        &end,
        &profiles_json,
        options,
    )?;
    let status = if diagnostics["total"] == 0 {
        "no_stored_syntax_diagnostics"
    } else {
        "diagnostics_found"
    };
    Ok(json!({
        "target": target, "mode": "lint", "status": status,
        "diagnostics": diagnostics,
        "coverage": {
            "scope": "indexed_sources_only", "indexed_source_files": source_files,
            "other_indexed_files": indexed_files - source_files, "languages": languages,
            "unindexed_files": "not_enumerated", "checks": ["stored_parser_diagnostics"],
            "limitations": "No style, type, semantic, or security rules. Excluded and unsupported files are not checked; absence of stored diagnostics does not prove syntactic validity."
        },
        "generation": generation,
    }))
}

pub(crate) fn collect_parse_violations(
    conn: &dyn LintLattice,
    scope: &LintScope,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let profiles = supported_language_profiles();
    let profiles_json = serde_json::to_string(&profiles)?;
    let prefix_target = scope.exact_prefix().unwrap_or("");
    let (lower, upper) = path_bounds(prefix_target);
    for (path, line, _end_line, language, message) in
        crate::store::lattice::LintLattice::lint_syntax_errors(
            conn,
            prefix_target,
            &lower,
            &upper,
            &profiles_json,
        )?
    {
        if !scope.in_scope(&path) {
            continue;
        }
        let (rule_id, severity) =
            if crate::languages::profile::language_profile::GrammarFidelity::for_language(&language)
                .is_best_effort()
            {
                (BuiltinRuleId::SyntaxParseGap, LintSeverity::Warn)
            } else {
                (BuiltinRuleId::SyntaxParse, LintSeverity::Error)
            };
        violations.push(LintViolation {
            category: LintCategory::Syntax,
            rule_id: LintViolation::static_rule_id(rule_id.as_str()),
            severity,
            path,
            line: Some(crate::models::sql_usize(line, 1)),
            column: None,
            message,
            invariant: None,
            rule_source: None,
            symbol: None,
            target: None,
            suggestion: None,
            fix: None,
            escalated: false,
            ..Default::default()
        });
    }
    Ok(())
}

fn push_syntax(
    violations: &mut Vec<LintViolation>,
    rule: &ResolvedRule<'_>,
    escalated: bool,
    loc: (&str, usize, &str),
    message: String,
    advice: (Option<&str>, Option<String>),
) {
    violations.push(LintViolation {
        category: LintCategory::Syntax,
        rule_id: LintViolation::static_rule_id(rule.decl.id),
        severity: if escalated {
            LintSeverity::Error
        } else {
            rule.severity()
        },
        path: loc.0.to_owned(),
        line: Some(loc.1),
        column: None,
        message,
        invariant: rule.invariant().map(str::to_owned),
        rule_source: None,
        symbol: Some(loc.2.to_owned()),
        target: None,
        suggestion: advice.0.map(str::to_owned),
        fix: advice.1,
        escalated,
        ..Default::default()
    });
}

pub(crate) fn collect_fact_budget_violations(
    conn: &dyn LintLattice,
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let rule = arch.settings.rule(BuiltinRuleId::SyntaxFactBudgetExceeded);
    if !rule.enabled() {
        return Ok(());
    }
    for_each_prod_node_with_detail_key(
        conn,
        index,
        NodeDetailKey::FACT_LIMIT_EXCEEDED,
        |qualname, path, line, details| {
            if details
                .get(NodeDetailKey::FACT_LIMIT_EXCEEDED)
                .and_then(Value::as_bool)
                == Some(true)
            {
                push_syntax(
                    violations,
                    &rule,
                    false,
                    (path, line, qualname),
                    format!("callable '{qualname}' exceeded ValueFlow fact extraction budget"),
                    (Some("Split oversized callable so static value-flow analysis stays within budget."), None),
                );
            }
        },
    )?;
    let pat = format!("%{}%", NodeDetailKey::FACT_LIMIT_EXCEEDED);
    let limit = acdd_core::contracts::limits::ingestion::CONFIG_DATA_MAX_NON_MODULE_NODES;
    for_each_node_in_scope(
        conn,
        index,
        crate::store::lattice::view::ScopedLintNodeFilter::ModuleWithDetail(&pat),
        |qualname, path, line, _end_line, details_raw| {
            let flagged = serde_json::from_str::<Value>(details_raw).is_ok_and(|details| {
                details
                    .get(NodeDetailKey::FACT_LIMIT_EXCEEDED)
                    .and_then(Value::as_bool)
                    == Some(true)
            });
            if flagged {
                let (message, hint) = if index.is_config_data_path(path) {
                    (
                        format!(
                            "data file '{path}' exceeded CONFIG_DATA fact extraction budget (limit {limit})"
                        ),
                        "Split bulk data files or classify generated bundles under file_roles.generated.",
                    )
                } else {
                    (
                        format!("module '{qualname}' exceeded ValueFlow fact extraction budget"),
                        "Split oversized module so static value-flow analysis stays within budget.",
                    )
                };
                push_syntax(
                    violations,
                    &rule,
                    false,
                    (path, line, qualname),
                    message,
                    (Some(hint), None),
                );
            }
            Ok(())
        },
    )
}

fn crate_or_package_bucket(path: &str) -> String {
    let mut parts = path.split('/');
    match (parts.next(), parts.next()) {
        (Some(root @ ("crates" | "packages")), Some(member)) => format!("{root}/{member}"),
        (Some("src"), _) => "src".to_owned(),
        _ => String::new(),
    }
}

fn package_bucket_for_node(
    path: &str,
    language: &str,
    dep_registry: Option<&DependencyRegistry>,
) -> String {
    match manifest_package_scope(dep_registry, language, path) {
        Some("") => "workspace-root".to_owned(),
        Some(scope) => scope.to_owned(),
        None => crate_or_package_bucket(path),
    }
}

fn is_homonym_row_visible(
    language: &str,
    has_parent: bool,
    own_public: Option<bool>,
    top_owner_public: Option<bool>,
) -> bool {
    let is_file_and_barrel = crate::languages::by_id(language).is_some_and(|p| {
        p.visibility_model()
            == crate::languages::profile::visibility::VisibilityModel::FileAndBarrel
    });
    if !is_file_and_barrel {
        return true;
    }
    if has_parent {
        top_owner_public == Some(true)
    } else {
        own_public == Some(true)
    }
}

fn is_homonym_excluded(
    index: &LintIndexData,
    conventions: &crate::spectrum::traversal::framework_conventions::FrameworkConventions,
    (path, line, language, node_hash): (&str, usize, &str, i64),
    (has_parent, own_public, top_owner_public): (bool, Option<bool>, Option<bool>),
) -> bool {
    let ws = crate::languages::types::workspace_path(path).0;
    index.file_role(path).is_archive()
        || index.is_test_location(path, line)
        || conventions.is_per_file_name(ws, node_hash)
        || !is_homonym_row_visible(language, has_parent, own_public, top_owner_public)
}

/// Function-local types cannot be reached by suffix resolution from other files, so only
/// module-scope nominal types participate in homonym detection.
pub(crate) fn collect_type_homonym_violations(
    conn: &dyn LintLattice,
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let rule = arch
        .settings
        .rule(BuiltinRuleId::SyntaxIntraCrateTypeHomonym);
    if !rule.enabled() {
        return Ok(());
    }
    let dep_registry = index.dependency_registry(conn);
    let conventions = index.framework_conventions(conn)?;

    type GroupKey = (String, String, String);
    let mut groups: BTreeMap<GroupKey, Vec<(String, String, usize)>> = BTreeMap::new();
    for (name, qualname, path, line, language, parent, is_pub, restricted, details) in
        crate::store::lattice::LintLattice::lint_type_homonym_rows(conn)?
    {
        let line = crate::models::sql_usize(line, 1);
        let vis = (parent.is_some(), is_pub, restricted);
        if is_homonym_excluded(index, conventions, (&path, line, &language, details), vis) {
            continue;
        }
        // A nested type is only reached through its owner, so it is keyed as `Parent.Inner`.
        let name = match parent {
            Some(parent) => format!("{parent}.{name}"),
            None => name,
        };
        let bucket = package_bucket_for_node(&path, &language, dep_registry);
        groups
            .entry((bucket, language, name))
            .or_default()
            .push((qualname, path, line));
    }
    for ((bucket, _lang, name), entries) in groups {
        let distinct_file_count = entries
            .iter()
            .map(|(_, p, _)| p.as_str())
            .collect::<BTreeSet<_>>()
            .len();
        if distinct_file_count < 2 {
            continue;
        }
        let scope_label = if bucket.is_empty() {
            "workspace"
        } else {
            bucket.as_str()
        };
        for (qualname, path, line) in entries {
            if !index.scope.in_scope(&path) {
                continue;
            }
            push_syntax(
                violations, &rule, false, (&path, line, &qualname),
                format!("type '{name}' ({qualname}) is declared in {distinct_file_count} distinct files inside '{scope_label}'"),
                (Some("Disambiguate intra-crate type homonyms so suffix resolution stays unique."), None),
            );
        }
    }
    Ok(())
}

/// Test files and test callables above the configured line limits (`syntax.test_file_lines_exceeded` and
/// `syntax.test_function_lines_exceeded`): callable spans from persisted nodes, file lengths from the digest-verified
/// source (not the last indexed declaration), source languages only.
pub(crate) fn collect_test_lines_violations(
    conn: &dyn LintLattice,
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    sources: ArchSourceProvider<'_>,
    enabled: &[BuiltinRuleId],
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let file_rule = arch
        .settings
        .rule(BuiltinRuleId::SyntaxTestFileLinesExceeded);
    let fn_rule = arch
        .settings
        .rule(BuiltinRuleId::SyntaxTestFunctionLinesExceeded);
    let max_file = file_rule.limit(RuleOption::MaxTestFileLines);
    let max_fn = fn_rule.limit(RuleOption::MaxTestFunctionLines);
    let (check_files, check_fns) = (
        enabled.contains(&BuiltinRuleId::SyntaxTestFileLinesExceeded),
        enabled.contains(&BuiltinRuleId::SyntaxTestFunctionLinesExceeded),
    );
    if check_fns {
        collect_test_function_violations(conn, index, &fn_rule, max_fn, violations)?;
    }
    // Without a workspace root no source can be digest-verified, so file lengths are not measurable.
    if !check_files || matches!(sources, ArchSourceProvider::Disk(None)) {
        return Ok(());
    }
    let mut cache = VerifiedSourceCache::new();
    for (path, info) in &index.files {
        let measured = info.role.is_test()
            && index.scope.in_scope(path)
            && info
                .language
                .is_some_and(|l| is_source_language(l.as_str()));
        if !measured {
            continue;
        }
        let lines = sources
            .read_source(conn, &mut cache, index, path)?
            .lines()
            .count();
        if lines > max_file {
            push_syntax(
                violations,
                &file_rule,
                false,
                (path, lines, path),
                format!("test file '{path}' has {lines} lines (limit {max_file})"),
                (
                    Some("Split the test file along behavior seams into table-driven matrices."),
                    None,
                ),
            );
        }
    }
    Ok(())
}

/// Test callables spanning more than `max_fn` lines, from persisted node spans.
fn collect_test_function_violations(
    conn: &dyn LintLattice,
    index: &LintIndexData,
    fn_rule: &ResolvedRule<'_>,
    max_fn: usize,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    for_each_node_in_scope(
        conn,
        index,
        crate::store::lattice::view::ScopedLintNodeFilter::TestSpanOver(max_fn),
        |qualname, path, line, end_line, _details_raw| {
            let lines = end_line.saturating_sub(line) + 1;
            push_syntax(
                violations,
                fn_rule,
                false,
                (path, line, qualname),
                format!("test '{qualname}' spans {lines} lines (limit {max_fn})"),
                (
                    Some("Split the test into table-driven rows or shared helpers."),
                    None,
                ),
            );
            Ok(())
        },
    )
}
