use super::design_depth::common::is_source_language;
use super::hygiene::baseline_source::BaselineSource;
use super::types::{
    manifest_package_scope, ArchSourceProvider, LintIndexData, LintScope, LintViolation,
};
use crate::db::analyze::file_domains::{classify_files, cognitive_complexity_limit};
use crate::db::paging::{self, QueryBudget};
use crate::db::reader::{selectors::path_bounds, sql::rows};
use crate::db::source::VerifiedSourceCache;
use crate::languages::dependency_registry::DependencyRegistry;
use crate::models::{
    details::{NodeDetailFlags, NodeDetailKey},
    tags::{EdgeKind, NodeKind},
};
use acdd_core::contracts::facts::FileRole;
use acdd_core::response::{Detail, QueryOptions};
use acdd_lint::{
    ArchitectureConfig, BuiltinRuleId, LintCategory, LintSeverity, ResolvedRule, RuleOption,
};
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

/// A declaration that extends a file's production lines unless it starts inside an inline test span.
fn is_prod_extent_node(is_test: bool, generated: bool, kind: &str) -> bool {
    !is_test && !generated && !matches!(kind, "module" | "file")
}

/// Production line count of extracted facts: the last line of a production declaration outside inline test spans.
pub(super) fn typed_prod_max_end(facts: &crate::models::Facts) -> Option<usize> {
    let spans = crate::db::test_scope::node_test_spans(&facts.nodes);
    (facts.nodes.iter())
        .filter(|n| is_prod_extent_node(n.is_test, n.generated, n.kind.as_str()))
        .filter(|n| !acdd_core::file_roles::is_test_line(&spans, false, n.line))
        .map(|n| n.end_line)
        .max()
}

/// The `syntax.file_prod_lines_exceeded` metric of the indexed files at or under each of `prefixes` (`""` = the
/// workspace), shared by lint and pre-edit headroom: the last line of a production declaration outside inline test
/// spans; test, documentation, and archive files have none.
pub(crate) fn prod_max_end_by_path(
    conn: &Connection,
    prefixes: &[&str],
) -> Result<BTreeMap<String, usize>> {
    let mut stmt = conn.prepare(
        "SELECT p.path, f.file_role, n.line, n.end_line, n.is_test, n.generated, n.kind,
                CASE WHEN n.is_test != 0 OR n.details LIKE '%cfg(%test%' THEN n.details END
         FROM json_each(?1) j
         JOIN path_dictionary p ON j.value = '' OR p.path = j.value
           OR (p.path >= j.value || '/' AND p.path < j.value || '0')
         JOIN files f ON f.path = p.path
         JOIN nodes n ON n.path_id = p.path_id",
    )?;
    let mut rows = stmt.query([serde_json::to_string(prefixes)?])?;
    // Per file: its role, inline test spans, and production declaration `(line, end_line)` ranges.
    type LineRanges = Vec<(usize, usize)>;
    let mut files: BTreeMap<String, (String, LineRanges, LineRanges)> = BTreeMap::new();
    while let Some(row) = rows.next()? {
        let (role, line, end_line) = (row.get(1)?, row.get::<_, i64>(2)?, row.get::<_, i64>(3)?);
        let (line, end_line) = (
            crate::models::sql_usize(line, 1),
            crate::models::sql_usize(end_line, 1),
        );
        let (is_test, details) = (row.get::<_, bool>(4)?, row.get::<_, Option<String>>(7)?);
        let (_, spans, nodes) = files
            .entry(row.get(0)?)
            .or_insert_with(|| (role, Vec::new(), Vec::new()));
        let flags = details.map(|d| NodeDetailFlags::from_json(&d));
        spans.extend(
            flags.and_then(|f| crate::db::test_scope::test_span(is_test, &f, line, end_line)),
        );
        if is_prod_extent_node(is_test, row.get(5)?, &row.get::<_, String>(6)?) {
            nodes.push((line, end_line));
        }
    }
    Ok(files
        .into_iter()
        .filter(|(_, (role, ..))| {
            let role = FileRole::parse(role).unwrap_or_default();
            !(role.is_test() || role.is_doc() || role.is_archive())
        })
        .filter_map(|(path, (_, spans, nodes))| {
            let prod = nodes
                .into_iter()
                .filter(|(line, _)| !acdd_core::file_roles::is_test_line(&spans, false, *line));
            Some((path, prod.map(|(_, end)| end).max()?))
        })
        .collect())
}

/// Indexed cognitive complexity score of a callable's details.
pub(super) fn cognitive_score(details: &Value) -> Option<usize> {
    details
        .get(NodeDetailKey::COGNITIVE_COMPLEXITY)
        .and_then(Value::as_u64)
        .map(crate::models::json_usize)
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
    let mut max_end_by_path = prod_max_end_by_path(conn, &[prefix_target])?;
    max_end_by_path.retain(|path, _| index.scope.in_scope(path));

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
                typed_prod_max_end(&typed.facts)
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
    let limit = cognitive_complexity_limit(Some(arch));
    let reports = classify_files(conn, &paths, limit, &QueryBudget::new(conn))?;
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

/// Test files and test callables above the configured line limits (`syntax.test_file_lines_exceeded` and
/// `syntax.test_function_lines_exceeded`): callable spans from persisted nodes, file lengths from the digest-verified
/// source (not the last indexed declaration), source languages only.
pub(super) fn collect_test_lines_violations(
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
    let prefix_target = index.scope.exact_prefix().unwrap_or("");
    let (lower, upper) = path_bounds(prefix_target);
    let mut stmt = conn.prepare(
        "SELECT p.path, n.qualname, n.line, n.end_line
         FROM nodes n
         JOIN path_dictionary p ON p.path_id = n.path_id
         WHERE n.generated = 0 AND n.is_test = 1 AND n.kind IN ('function', 'method')
           AND n.end_line - n.line + 1 > ?4
           AND (?1 = '' OR p.path = ?1 OR (p.path >= ?2 AND p.path < ?3))",
    )?;
    let mut rows = stmt.query(rusqlite::params![prefix_target, lower, upper, max_fn])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(0)?;
        if index.file_role(&path).is_archive() || !index.scope.in_scope(&path) {
            continue;
        }
        let qualname: String = row.get(1)?;
        let (line, end_line) = (
            crate::models::sql_usize(row.get::<_, i64>(2)?, 1),
            crate::models::sql_usize(row.get::<_, i64>(3)?, 1),
        );
        let lines = end_line.saturating_sub(line) + 1;
        push_syntax(
            violations,
            fn_rule,
            false,
            (&path, line, &qualname),
            format!("test '{qualname}' spans {lines} lines (limit {max_fn})"),
            (
                Some("Split the test into table-driven rows or shared helpers."),
                None,
            ),
        );
    }
    Ok(())
}

/// Baseline cognitive-complexity scores keyed by `(path, qualname)`.
pub(crate) type CognitiveScores = BTreeMap<(String, String), usize>;
/// Production callable above the configured limit: `(qualname, path, line, score)`.
type OverLimitCallable = (String, String, usize, usize);

/// Calls `on_callable` with every declaration (and its cognitive-complexity score, when recorded) extracted from the baseline sources of `paths`; returns `false` when the baseline revision is unavailable.
fn for_each_baseline_callable(
    baseline: &BaselineSource<'_>,
    mut paths: Vec<&str>,
    mut on_callable: impl FnMut(&str, &crate::models::Node, Option<usize>),
) -> bool {
    paths.sort_unstable();
    paths.dedup();
    baseline.read(&paths, |path, src| {
        let Some(lang) = crate::languages::for_path(Path::new(path)) else {
            return;
        };
        let Some(Ok(typed)) = src.map(|source| crate::ast::extract_typed(path, lang.id(), source))
        else {
            return;
        };
        for node in &typed.facts.nodes {
            on_callable(path, node, cognitive_score(&node.details));
        }
    })
}

fn load_baseline_cognitive_scores(
    baseline: &BaselineSource<'_>,
    paths: Vec<&str>,
) -> (CognitiveScores, bool) {
    let mut scores = CognitiveScores::new();
    let available = for_each_baseline_callable(baseline, paths, |path, node, score| {
        if let Some(score) = score {
            scores.insert((path.to_owned(), node.qualname.clone()), score);
        }
    });
    (scores, available)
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
            let score = cognitive_score(details).unwrap_or(0);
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
    if over_limit.is_empty() {
        return Ok(());
    }
    let has_baseline = match *baseline_source {
        BaselineSource::None => false,
        BaselineSource::Git(root, _) => acdd_core::git::ensure_git_repo(root).is_ok(),
        BaselineSource::Files(_) => true,
    };
    let baseline = if has_baseline {
        // Only callables inside the growth-only band need baseline sources.
        let ratchet: Vec<_> = over_limit
            .iter()
            .filter(|c| {
                cognitive
                    .count(RuleOption::MaxCognitiveComplexityCeiling)
                    .is_none_or(|ceiling| c.3 <= ceiling)
            })
            .collect();
        Some(ratchet_baseline_scores(
            conn,
            index,
            baseline_source,
            &ratchet,
        )?)
    } else {
        None
    };
    report_cognitive_complexity(arch, over_limit, baseline.as_ref(), violations);
    Ok(())
}

/// Baseline scores of the ratchet callables. A callable missing at its own `(path, qualname)` inherits the score of its moved origin (see [`moved_credits`]; moved destinations are never at a baseline `(path, qualname)`, so credits never override exact scores); without one it reports as new.
fn ratchet_baseline_scores(
    conn: &Connection,
    index: &LintIndexData,
    baseline_source: &BaselineSource<'_>,
    ratchet: &[&OverLimitCallable],
) -> Result<CognitiveScores> {
    let paths = ratchet.iter().map(|c| c.1.as_str()).collect();
    let (mut scores, available) = load_baseline_cognitive_scores(baseline_source, paths);
    let missed = ratchet
        .iter()
        .any(|(qualname, path, ..)| !scores.contains_key(&(path.clone(), qualname.clone())));
    if missed && available {
        scores.extend(moved_credits(conn, index, baseline_source)?);
    }
    Ok(scores)
}

/// Language and file-relative qualified name of a moved callable.
pub(super) type MovedKey = (&'static str, String);
/// Callable `(path, qualname)`.
pub(super) type Identity = (String, String);
/// Production callable of a changed baseline file (scored or not, `public` per the baseline visibility flags): a moved
/// origin once it is absent from the current index.
#[derive(Clone)]
pub(super) struct MovedOrigin {
    pub(super) identity: Identity,
    pub(super) name: String,
    pub(super) key: MovedKey,
    pub(super) score: Option<usize>,
    pub(super) public: bool,
}

/// Baseline scores credited to moved callables, keyed by their current `(path, qualname)`.
///
/// An origin no longer exists at its baseline `(path, qualname)` anywhere in the index. Destinations are all current production callables (any score, inside or outside the lint target, tracked or not) sharing an origin's key that are not at a baseline `(path, qualname)`. A Git rename edge credits the destination in the renamed file and consumes its origin; otherwise a key credits only when exactly one origin and exactly one destination remain, so any ambiguity reports as new.
fn moved_credits(
    conn: &Connection,
    index: &LintIndexData,
    baseline_source: &BaselineSource<'_>,
) -> Result<CognitiveScores> {
    let changed = baseline_source.changed_origins();
    let (renamed_from, mut origins) =
        changed_baseline_callables(baseline_source, changed, |path| index.file_role(path));
    let names: BTreeSet<&str> = origins.iter().map(|o| o.name.as_str()).collect();
    let mut current = BTreeSet::new();
    let mut destinations = indexed_namesakes(conn, index, &names, &mut current)?;
    origins.retain(|o| !current.contains(&o.identity));
    destinations.retain(|(_, key)| origins.iter().any(|o| o.key == *key));
    let mut at_baseline = BTreeSet::new();
    let paths = destinations.iter().map(|d| d.0 .0.as_str()).collect();
    for_each_baseline_callable(baseline_source, paths, |path, node, _| {
        if is_callable(node.kind) {
            at_baseline.insert((path.to_owned(), node.qualname.clone()));
        }
    });
    destinations.retain(|(identity, _)| !at_baseline.contains(identity));
    Ok(credit_moves(origins, destinations, &renamed_from))
}

/// Credits destinations (callables at no baseline `(path, qualname)`) with the scores of their moved origins: a Git
/// rename edge (`renamed_from`: current path -> baseline path) credits and consumes its origin; otherwise a key
/// credits only when exactly one origin and exactly one destination remain, so any ambiguity reports as new.
pub(super) fn credit_moves(
    mut origins: Vec<MovedOrigin>,
    mut destinations: Vec<(Identity, MovedKey)>,
    renamed_from: &BTreeMap<String, String>,
) -> CognitiveScores {
    let mut credits = CognitiveScores::new();
    destinations.retain(|(identity, key)| {
        let renamed = renamed_from.get(&identity.0);
        let found = origins
            .iter()
            .position(|o| o.key == *key && Some(&o.identity.0) == renamed);
        let Some(i) = found else {
            return true;
        };
        // An unscored origin is consumed but credits no baseline score.
        if let Some(score) = origins.swap_remove(i).score {
            credits.insert(identity.clone(), score);
        }
        false
    });
    for (identity, key) in &destinations {
        let candidates: Vec<_> = origins.iter().filter(|o| o.key == *key).collect();
        let destination_count = destinations.iter().filter(|d| d.1 == *key).count();
        if let ([origin], 1) = (&candidates[..], destination_count) {
            credits.extend(origin.score.map(|score| (identity.clone(), score)));
        }
    }
    credits
}

/// Production callables (by `role_of`) of the `changed` baseline files (`(path, renamed_to)`), and the Git rename map
/// (current path -> baseline path).
pub(super) fn changed_baseline_callables(
    baseline_source: &BaselineSource<'_>,
    changed: impl IntoIterator<Item = (String, Option<String>)>,
    role_of: impl Fn(&str) -> FileRole,
) -> (BTreeMap<String, String>, Vec<MovedOrigin>) {
    let mut renamed_from = BTreeMap::new();
    let mut paths = Vec::new();
    for (path, renamed_to) in changed {
        let production = matches!(role_of(&path), FileRole::Production);
        if production && crate::languages::for_path(Path::new(&path)).is_some() {
            if let Some(to) = renamed_to {
                renamed_from.insert(to, path.clone());
            }
            paths.push(path);
        }
    }
    let mut callables = Vec::new();
    let paths = paths.iter().map(String::as_str).collect();
    for_each_baseline_callable(baseline_source, paths, |path, node, score| {
        if is_callable(node.kind) && !node.is_test && !node.generated {
            callables.push(MovedOrigin {
                identity: (path.to_owned(), node.qualname.clone()),
                name: node.name.clone(),
                key: moved_key(path, &node.qualname),
                score,
                public: NodeDetailFlags::from_value(&node.details).is_public,
            });
        }
    });
    (renamed_from, callables)
}

/// Records into `current` every indexed callable `(path, qualname)` named one of `names` (whole index, independent of the lint target and of complexity telemetry) and returns the production ones with their keys.
fn indexed_namesakes(
    conn: &Connection,
    index: &LintIndexData,
    names: &BTreeSet<&str>,
    current: &mut BTreeSet<Identity>,
) -> Result<Vec<(Identity, MovedKey)>> {
    let mut stmt = conn.prepare(
        "SELECT p.path, n.qualname, n.is_test OR n.generated, n.kind FROM nodes n
         JOIN path_dictionary p ON p.path_id = n.path_id
         WHERE n.name IN (SELECT value FROM json_each(?1))",
    )?;
    let mut rows = stmt.query([serde_json::to_string(names)?])?;
    let mut production = Vec::new();
    while let Some(row) = rows.next()? {
        if !NodeKind::parse(&row.get::<_, String>(3)?).is_some_and(is_callable) {
            continue;
        }
        let identity: Identity = (row.get(0)?, row.get(1)?);
        if !row.get::<_, bool>(2)? && matches!(index.file_role(&identity.0), FileRole::Production) {
            production.push((identity.clone(), moved_key(&identity.0, &identity.1)));
        }
        current.insert(identity);
    }
    Ok(production)
}

/// Moves only follow functions and methods; other declarations never count as origins or destinations.
pub(super) fn is_callable(kind: NodeKind) -> bool {
    matches!(kind, NodeKind::Function | NodeKind::Method)
}

/// Language and file-relative qualified name: identical before and after a file rename, split, or move.
pub(super) fn moved_key(path: &str, qualname: &str) -> MovedKey {
    let lang = crate::languages::for_path(Path::new(path)).map_or("", |l| l.id());
    let local = qualname
        .strip_prefix(crate::languages::module_name(path).as_str())
        .and_then(|rest| rest.strip_prefix('.'))
        .unwrap_or(qualname);
    (lang, local.to_owned())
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
