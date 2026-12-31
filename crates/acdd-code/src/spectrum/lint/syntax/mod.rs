use super::design_depth::common::is_source_language;
use super::types::{
    manifest_package_scope, ArchSourceProvider, LintIndexData, LintScope, LintViolation,
};
use crate::languages::dependency_registry::DependencyRegistry;
use crate::lint_contract::{
    ArchitectureConfig, BuiltinRuleId, LintCategory, LintSeverity, ResolvedRule, RuleOption,
};
use crate::models::{
    details::NodeDetailKey,
    tags::{EdgeKind, NodeKind},
};
use crate::store::paging;
use crate::store::reader::{selectors::path_bounds, sql::rows};
use crate::store::source::VerifiedSourceCache;
use acdd_core::response::{Detail, QueryOptions};
use anyhow::{ensure, Result};
use node_scan::{for_each_node_in_scope, for_each_prod_node_with_detail_key};
use rusqlite::{Connection, ToSql};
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
pub fn syntax_paged(conn: &Connection, target: &str, options: &QueryOptions) -> Result<Value> {
    let generation = paging::generation(conn, options)?;
    let normalized = target.trim();
    let path = normalized.trim_end_matches('/');
    ensure!(
        !normalized.starts_with('/') && !path.split('/').any(|part| part == ".."),
        "lint target must be an indexed workspace-relative path or empty for the workspace"
    );
    let (prefix, end) = path_bounds(path);
    let profiles = supported_language_profiles();
    let profiles_json = serde_json::to_string(&profiles)?;
    let params: &[&dyn ToSql] = &[&path, &prefix, &end, &profiles_json];
    let scope = "(?1='' OR f.path=?1 OR (f.path>=?2 AND f.path<?3))";
    let supported = "f.language IN (SELECT value FROM json_each(?4))";
    let indexed_files = paging::count(
        conn,
        &format!("SELECT count(*) FROM files f WHERE f.status='indexed' AND ({scope})"),
        &params[..3],
    )?;
    ensure!(
        path.is_empty() || indexed_files > 0,
        "PATH_NOT_INDEXED: '{path}' was not found in the indexed inventory"
    );
    let source_files = paging::count(
        conn,
        &format!(
            "SELECT count(*) FROM files f WHERE f.status='indexed' AND ({scope}) AND {supported}"
        ),
        params,
    )?;
    ensure!(source_files > 0, "lint target has no indexed source files with a compiled language profile; excluded, unsupported, and documentation files are not syntax-checked");
    let mut languages = rows(conn, &format!("SELECT f.language,count(*) files FROM files f WHERE f.status='indexed' AND ({scope}) AND {supported} GROUP BY f.language ORDER BY f.language"), params, profiles.len())?;
    for language in &mut languages {
        let scope = language["language"]
            .as_str()
            .and_then(crate::languages::by_id)
            .map_or("stored Tree-sitter syntax diagnostics", |profile| {
                profile.diagnostic_scope()
            });
        language["diagnostic_scope"] = json!(scope);
    }
    let message = if options.detail == Detail::Full {
        "e.message"
    } else {
        "substr(e.message,1,512)"
    };
    let diagnostics = paging::query(conn, &format!("SELECT 'syntax.parse' rule_id,'error' severity,f.language,e.path,e.line,{message} message,{} message_truncated FROM errors e JOIN files f ON f.path=e.path WHERE {scope} AND {supported} ORDER BY e.path,e.line,e.message,e.rowid", if options.detail == Detail::Full { "0" } else { "length(e.message)>512" }), params, options)?;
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
    conn: &Connection,
    scope: &LintScope,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let profiles = supported_language_profiles();
    let profiles_json = serde_json::to_string(&profiles)?;
    let prefix_target = scope.exact_prefix().unwrap_or("");
    let (lower, upper) = path_bounds(prefix_target);
    let mut stmt = conn.prepare(
        "SELECT e.path, e.line, e.message
         FROM errors e
         JOIN files f ON f.path = e.path
         WHERE (?1 = '' OR e.path = ?1 OR (e.path >= ?2 AND e.path < ?3))
           AND f.language IN (SELECT value FROM json_each(?4))
         ORDER BY e.path, e.line, e.message, e.rowid",
    )?;
    let mut rows = stmt.query(rusqlite::params![
        prefix_target,
        lower,
        upper,
        profiles_json
    ])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(0)?;
        if !scope.in_scope(&path) {
            continue;
        }
        let line: i64 = row.get(1)?;
        let message: String = row.get(2)?;
        violations.push(LintViolation {
            category: LintCategory::Syntax,
            rule_id: LintViolation::static_rule_id(BuiltinRuleId::SyntaxParse.as_str()),
            severity: LintSeverity::Error,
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
    conn: &Connection,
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
        "n.is_test = 0 AND n.kind = 'module' AND n.details LIKE ?4",
        &pat,
        |qualname, path, line, row| {
            let details_raw: String = row.get(4)?;
            let flagged = serde_json::from_str::<Value>(&details_raw).is_ok_and(|details| {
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
    conn: &Connection,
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

    let sql = format!(
        "SELECT n.name, n.qualname, p.path, n.line, n.language,
                (SELECT owner.name FROM edges c JOIN nodes owner ON owner.node_hash = c.src_hash
                 WHERE c.kind = '{contains}' AND c.dst_hash = n.node_hash
                   AND owner.kind IN ('{class}', '{strukt}', '{enm}', '{trt}', '{iface}') LIMIT 1) AS parent,
                json_extract(n.details, '$.is_public') AS is_public,
                (WITH RECURSIVE anc(h, depth) AS (
                     SELECT c.src_hash, 1 FROM edges c
                     WHERE c.kind = '{contains}' AND c.dst_hash = n.node_hash
                     UNION
                     SELECT c.src_hash, anc.depth + 1 FROM edges c JOIN anc ON c.dst_hash = anc.h
                     WHERE c.kind = '{contains}')
                 SELECT json_extract(owner.details, '$.is_public') FROM anc
                 JOIN nodes owner ON owner.node_hash = anc.h
                 WHERE owner.kind IN ('{class}', '{strukt}', '{enm}', '{trt}', '{iface}')
                 ORDER BY anc.depth DESC LIMIT 1) AS top_owner_is_public,
                n.node_hash
         FROM nodes n
         JOIN path_dictionary p ON p.path_id = n.path_id
         WHERE n.kind IN ('{class}', '{strukt}', '{enm}', '{trt}', '{iface}')
           AND n.is_test = 0 AND n.generated = 0
           AND NOT EXISTS (
               WITH RECURSIVE anc(h) AS (
                   SELECT c.src_hash FROM edges c
                   WHERE c.kind = '{contains}' AND c.dst_hash = n.node_hash
                   UNION
                   SELECT c.src_hash FROM edges c JOIN anc ON c.dst_hash = anc.h
                   WHERE c.kind = '{contains}')
               SELECT 1 FROM anc JOIN nodes owner ON owner.node_hash = anc.h
               WHERE owner.kind IN ('{func}', '{method}'))
         ORDER BY p.path, n.line, n.id",
        contains = EdgeKind::Contains.as_str(),
        func = NodeKind::Function.as_str(),
        method = NodeKind::Method.as_str(),
        class = NodeKind::Class.as_str(),
        strukt = NodeKind::Struct.as_str(),
        enm = NodeKind::Enum.as_str(),
        trt = NodeKind::Trait.as_str(),
        iface = NodeKind::Interface.as_str(),
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query([])?;
    type GroupKey = (String, String, String);
    let mut groups: BTreeMap<GroupKey, Vec<(String, String, usize)>> = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let (name, qualname, path, line, language): (String, String, String, usize, String) = (
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            crate::models::sql_usize(row.get::<_, i64>(3)?, 1),
            row.get(4)?,
        );
        let parent = row.get::<_, Option<String>>(5)?;
        let vis = (parent.is_some(), row.get(6)?, row.get(7)?);
        if is_homonym_excluded(
            index,
            conventions,
            (&path, line, &language, row.get(8)?),
            vis,
        ) {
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
    conn: &Connection,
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
            && info.language.as_deref().is_some_and(is_source_language);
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
    conn: &Connection,
    index: &LintIndexData,
    fn_rule: &ResolvedRule<'_>,
    max_fn: usize,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    for_each_node_in_scope(
        conn,
        index,
        "n.is_test = 1 AND n.kind IN ('function', 'method') AND n.end_line - n.line + 1 > ?4",
        &max_fn,
        |qualname, path, line, row| {
            let end_line = crate::models::sql_usize(row.get::<_, i64>(3)?, 1);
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
