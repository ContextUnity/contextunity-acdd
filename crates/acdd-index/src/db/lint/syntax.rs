use super::hygiene::baseline_source::BaselineSource;
use super::types::{manifest_package_scope, LintIndexData, LintScope, LintViolation};
use crate::db::analyze::file_domains::classify_files;
use crate::db::paging::{self, QueryBudget};
use crate::db::reader::{selectors::path_bounds, sql::rows};
use crate::languages::dependency_registry::DependencyRegistry;
use crate::models::{
    details::NodeDetailKey,
    tags::{EdgeKind, NodeKind},
};
use acdd_core::lint::{
    ArchitectureConfig, BuiltinRuleId, LintCategory, LintSeverity, ResolvedRule, RuleOption,
};
use acdd_core::response::{Detail, QueryOptions};
use anyhow::{ensure, Result};
use rusqlite::{Connection, ToSql};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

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
        &format!("SELECT count(*) FROM files f WHERE {scope}"),
        &params[..3],
    )?;
    ensure!(
        path.is_empty() || indexed_files > 0,
        "PATH_NOT_INDEXED: '{path}' was not found in the indexed inventory"
    );
    let source_files = paging::count(
        conn,
        &format!("SELECT count(*) FROM files f WHERE {scope} AND {supported}"),
        params,
    )?;
    ensure!(source_files > 0, "lint target has no indexed source files with a compiled language profile; excluded, unsupported, and documentation files are not syntax-checked");
    let mut languages = rows(conn, &format!("SELECT f.language,count(*) files FROM files f WHERE {scope} AND {supported} GROUP BY f.language ORDER BY f.language"), params, profiles.len())?;
    for language in &mut languages {
        language["diagnostic_scope"] = json!(match language["language"].as_str() {
            Some("vue") => "embedded JavaScript/TypeScript scripts; template and style syntax are not checked",
            Some("html") if crate::languages::by_id("javascript").is_some() => "HTML grammar and executable inline JavaScript; styles and template expressions are not checked",
            Some("html") => "HTML grammar only; inline JavaScript requires the JavaScript profile",
            _ => "stored Tree-sitter syntax diagnostics",
        });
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

pub(super) fn collect_parse_violations(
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
            rule_id: BuiltinRuleId::SyntaxParse.to_string(),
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
        rule_id: rule.decl.id.to_owned(),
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
    });
}

fn is_production_node_in_scope(index: &LintIndexData, path: &str, line: usize) -> bool {
    !index.file_role(path).is_archive()
        && index.scope.in_scope(path)
        && !index.is_test_location(path, line)
}

fn for_each_prod_node_with_detail_key<F>(
    conn: &Connection,
    index: &LintIndexData,
    detail_key: &str,
    mut on_node: F,
) -> Result<()>
where
    F: FnMut(&str, &str, usize, &Value),
{
    let prefix_target = index.scope.exact_prefix().unwrap_or("");
    let (lower, upper) = path_bounds(prefix_target);
    let pat = format!("%{detail_key}%");
    let mut stmt = conn.prepare(
        "SELECT n.qualname, p.path, n.line, n.details
         FROM nodes n
         JOIN path_dictionary p ON p.path_id = n.path_id
         WHERE n.is_test = 0 AND n.generated = 0
           AND n.kind NOT IN ('module', 'file')
           AND (?1 = '' OR p.path = ?1 OR (p.path >= ?2 AND p.path < ?3))
           AND n.details LIKE ?4
         ORDER BY p.path, n.line, n.id",
    )?;
    let mut rows = stmt.query(rusqlite::params![prefix_target, lower, upper, pat])?;
    while let Some(row) = rows.next()? {
        let (qualname, path, line): (String, String, usize) = (
            row.get(0)?,
            row.get(1)?,
            crate::models::sql_usize(row.get::<_, i64>(2)?, 1),
        );
        if !is_production_node_in_scope(index, &path, line) {
            continue;
        }
        let details_raw: String = row.get(3)?;
        let Ok(details) = serde_json::from_str::<Value>(&details_raw) else {
            continue;
        };
        on_node(&qualname, &path, line, &details);
    }
    Ok(())
}

pub(super) fn collect_fact_budget_violations(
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

/// Function-local types cannot be reached by suffix resolution from other files, so only
/// module-scope nominal types participate in homonym detection.
pub(super) fn collect_type_homonym_violations(
    conn: &Connection,
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    workspace_root: Option<&Path>,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let rule = arch
        .settings
        .rule(BuiltinRuleId::SyntaxIntraCrateTypeHomonym);
    if !rule.enabled() {
        return Ok(());
    }
    let dep_registry = index.dependency_registry(conn, workspace_root);

    let sql = format!(
        "SELECT n.name, n.qualname, p.path, n.line, n.language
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
        if index.file_role(&path).is_archive() || index.is_test_location(&path, line) {
            continue;
        }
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

pub(super) fn collect_file_prod_lines_violations(
    conn: &Connection,
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    baseline: &BaselineSource<'_>,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let rule = arch
        .settings
        .rule(BuiltinRuleId::SyntaxFileProdLinesExceeded);
    let max_error = rule.count(RuleOption::MaxFileProdLinesError);
    if !rule.enabled() {
        return Ok(());
    }
    let prefix_target = index.scope.exact_prefix().unwrap_or("");
    let (lower, upper) = path_bounds(prefix_target);
    let mut stmt = conn.prepare(
        "SELECT p.path, n.line, n.end_line
         FROM nodes n
         JOIN path_dictionary p ON p.path_id = n.path_id
         WHERE n.is_test = 0 AND n.generated = 0
           AND n.kind NOT IN ('module', 'file')
           AND (?1 = '' OR p.path = ?1 OR (p.path >= ?2 AND p.path < ?3))
         ORDER BY p.path, n.end_line DESC",
    )?;
    let mut rows = stmt.query(rusqlite::params![prefix_target, lower, upper])?;
    let mut max_end_by_path: BTreeMap<String, usize> = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let path: String = row.get(0)?;
        let line = crate::models::sql_usize(row.get::<_, i64>(1)?, 1);
        let end_line = crate::models::sql_usize(row.get::<_, i64>(2)?, 1);
        if !is_production_node_in_scope(index, &path, line) {
            continue;
        }
        max_end_by_path
            .entry(path)
            .and_modify(|cur| *cur = (*cur).max(end_line))
            .or_insert(end_line);
    }

    // Lazy Git-baseline ratchet: only inspect Git blobs for files exceeding `max_file_prod_lines_error`.
    let mut baseline_max_end: BTreeMap<String, Option<usize>> = BTreeMap::new();
    if let Some(err_limit) = max_error {
        let over_err: Vec<&str> = max_end_by_path
            .iter()
            .filter_map(|(path, &max_end)| (max_end > err_limit).then_some(path.as_str()))
            .collect();
        baseline.read(&over_err, |path, src| {
            let base_end = src.and_then(|source| {
                let lang = crate::languages::for_path(Path::new(path))?;
                let typed = crate::ast::extract_typed(path, lang.id(), source).ok()?;
                typed
                    .facts
                    .nodes
                    .iter()
                    .filter(|n| {
                        !n.is_test && !n.generated && !matches!(n.kind.as_str(), "module" | "file")
                    })
                    .map(|n| n.end_line)
                    .max()
            });
            baseline_max_end.insert(path.to_owned(), base_end);
        });
    }

    let mut pending = Vec::new();
    for (path, &max_end) in &max_end_by_path {
        let ratchet_error = max_error
            .filter(|&err_limit| max_end > err_limit)
            .and_then(|err_limit| baseline_max_end.get(path).map(|base| (err_limit, *base)))
            .filter(|(_, base_end)| base_end.is_none_or(|b| max_end > b));
        let (escalated, detail) = if let Some((err_limit, base_end)) = ratchet_error {
            let base_desc =
                base_end.map_or_else(|| "new file".to_owned(), |b| format!("baseline {b}"));
            (true, format!("error ratchet {err_limit}, {base_desc}"))
        } else if let Some(limit) = rule
            .count(RuleOption::MaxFileProdLines)
            .filter(|&l| max_end > l)
        {
            (false, format!("limit {limit}"))
        } else {
            continue;
        };
        pending.push((path.as_str(), max_end, escalated, detail));
    }
    if pending.is_empty() {
        return Ok(());
    }
    // One batched file-domain pass for every violating file (no per-file graph loads).
    let paths: Vec<&str> = pending.iter().map(|(path, ..)| *path).collect();
    let reports = classify_files(conn, &paths, arch, &QueryBudget::new(conn))?;
    for (path, max_end, escalated, detail) in pending {
        let report = &reports[path];
        push_syntax(
            violations,
            &rule,
            escalated,
            (path, max_end, path),
            format!(
                "file '{path}' reaches production line {max_end} ({detail}, file domain {})",
                report.classification.as_str()
            ),
            (
                Some("Split oversized production module into focused submodules."),
                Some(report.split_plan.join(" ")),
            ),
        );
    }
    Ok(())
}

/// Baseline cognitive-complexity scores keyed by `(path, qualname)`.
pub(crate) type CognitiveScores = BTreeMap<(String, String), usize>;
/// Production callable above the configured limit: `(qualname, path, line, score)`.
type OverLimitCallable = (String, String, usize, usize);

/// Record the cognitive-complexity score of every callable extracted from `source` into `scores`.
fn insert_cognitive_scores(scores: &mut CognitiveScores, path: &str, source: &str) {
    let Some(lang) = crate::languages::for_path(Path::new(path)) else {
        return;
    };
    let Ok(typed) = crate::ast::extract_typed(path, lang.id(), source) else {
        return;
    };
    for node in &typed.facts.nodes {
        if let Some(score) = node
            .details
            .get(NodeDetailKey::COGNITIVE_COMPLEXITY)
            .and_then(Value::as_u64)
        {
            scores.insert(
                (path.to_owned(), node.qualname.clone()),
                crate::models::json_usize(score),
            );
        }
    }
}

fn load_baseline_cognitive_scores(
    baseline: &BaselineSource<'_>,
    mut paths: Vec<&str>,
) -> CognitiveScores {
    let mut scores = CognitiveScores::new();
    paths.sort_unstable();
    paths.dedup();
    baseline.read(&paths, |path, src| {
        if let Some(source) = src {
            insert_cognitive_scores(&mut scores, path, source);
        }
    });
    scores
}

fn over_limit_callables(
    conn: &Connection,
    index: &LintIndexData,
    arch: &ArchitectureConfig,
) -> Result<Vec<OverLimitCallable>> {
    let mut over_limit = Vec::new();
    let rule = arch
        .settings
        .rule(BuiltinRuleId::SyntaxCognitiveComplexityExceeded);
    if !rule.enabled() {
        return Ok(over_limit);
    }
    let limit = rule.limit(RuleOption::MaxCognitiveComplexity);
    for_each_prod_node_with_detail_key(
        conn,
        index,
        NodeDetailKey::COGNITIVE_COMPLEXITY,
        |qualname, path, line, details| {
            let score = details
                .get(NodeDetailKey::COGNITIVE_COMPLEXITY)
                .and_then(Value::as_u64)
                .map(crate::models::json_usize)
                .unwrap_or(0);
            if score > limit {
                over_limit.push((qualname.to_owned(), path.to_owned(), line, score));
            }
        },
    )?;
    Ok(over_limit)
}

pub(super) fn collect_cognitive_complexity_violations(
    conn: &Connection,
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    baseline_source: &BaselineSource<'_>,
    violations: &mut Vec<LintViolation>,
) -> Result<()> {
    let cognitive = arch
        .settings
        .rule(BuiltinRuleId::SyntaxCognitiveComplexityExceeded);
    let over_limit = over_limit_callables(conn, index, arch)?;
    let has_baseline = match *baseline_source {
        BaselineSource::None => false,
        BaselineSource::Git(root, _) => acdd_core::git::ensure_git_repo(root).is_ok(),
        BaselineSource::Files(_) => true,
    };
    let baseline = (has_baseline && !over_limit.is_empty()).then(|| {
        // Only callables inside the growth-only band need baseline sources.
        let ratchet = over_limit
            .iter()
            .filter(|c| {
                cognitive
                    .count(RuleOption::MaxCognitiveComplexityCeiling)
                    .is_none_or(|ceiling| c.3 <= ceiling)
            })
            .map(|c| c.1.as_str());
        load_baseline_cognitive_scores(baseline_source, ratchet.collect())
    });
    report_cognitive_complexity(arch, over_limit, baseline.as_ref(), violations);
    Ok(())
}

/// Shared live/eval reporter: callables above the ceiling always report; callables between limit and ceiling ratchet against `baseline` when present.
fn report_cognitive_complexity(
    arch: &ArchitectureConfig,
    over_limit: Vec<OverLimitCallable>,
    baseline: Option<&CognitiveScores>,
    violations: &mut Vec<LintViolation>,
) {
    let rule = arch
        .settings
        .rule(BuiltinRuleId::SyntaxCognitiveComplexityExceeded);
    let limit = rule.limit(RuleOption::MaxCognitiveComplexity);
    let ceiling = rule.count(RuleOption::MaxCognitiveComplexityCeiling);
    for (qualname, path, line, score) in over_limit {
        let message = match baseline {
            _ if ceiling.is_some_and(|ceiling| score > ceiling) => format!(
                "callable '{qualname}' has cognitive complexity {score} (limit {limit}, ceiling {})",
                ceiling.unwrap_or(limit)
            ),
            Some(scores) => match scores.get(&(path.clone(), qualname.clone())).copied() {
                Some(base) if score <= base => continue,
                Some(base) => format!(
                    "callable '{qualname}' has cognitive complexity {score} (limit {limit}, baseline {base})"
                ),
                None => format!(
                    "callable '{qualname}' has cognitive complexity {score} (limit {limit}, new)"
                ),
            },
            None => format!("callable '{qualname}' has cognitive complexity {score} (limit {limit})"),
        };
        push_syntax(
            violations,
            &rule,
            false,
            (&path, line, &qualname),
            message,
            (
                Some("Decompose deeply nested control flow into cohesive domain helpers."),
                None,
            ),
        );
    }
}
