use crate::models::tags::CoverageStatus;
use crate::spectrum::traversal::cycles;
use crate::store::commitments::{read_metadata, MetadataKey};
use crate::store::facade::codemap_handle::IndexError;
use crate::store::reader::projection;
use crate::store::reader::selectors::{decode_code_node_ref, path_bounds};
use crate::store::reader::sql::NON_GENERATED_COVERAGE_OWNER_SQL;
use crate::store::{paging, source};
use acdd_core::contracts::facts::UnresolvedReason;
use acdd_core::ports::code_client::analyze::{
    AnalyzeCyclesView, OmittedCyclesView, ParseErrorLanguageView, ResolutionCauseCountView,
    ResolutionLanguageView, ResolutionStatusCountView, SummaryAnalyzeView,
    SummaryDocDiagnosticView, SummaryErrorRowView, SummaryResolutionRowView, SummaryTopFileView,
};
use acdd_core::ports::code_client::common::CodePageView;
use acdd_core::response::{Detail, QueryOptions};
use anyhow::{bail, Context, Result};
use rusqlite::{Connection, ToSql};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path};

pub(super) fn is_query_budget_exhaustion(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<IndexError>(),
            Some(IndexError::OperationInterrupted(_) | IndexError::RowBudgetExceeded(_))
        ) || cause
            .downcast_ref::<rusqlite::Error>()
            .is_some_and(|error| {
                matches!(
                    error,
                    rusqlite::Error::SqliteFailure(sqlite_error, _)
                        if matches!(
                            sqlite_error.code,
                            rusqlite::ErrorCode::OperationInterrupted | rusqlite::ErrorCode::TooBig
                        )
                )
            })
    })
}

fn sql_schema_hint(error: anyhow::Error) -> anyhow::Error {
    let message = error.to_string();
    if message.contains("no such column") || message.contains("no such table") {
        error.context(format!("{message}; Schema hint: nodes(node_id, id, kind, name, qualname, path_id, line, end_line, is_test, language, generated, details, node_hash, owner_path_id) joins path_dictionary(path_id, path) on path_id; edges(src_hash, kind, dst_hash, path_id, line, evidence_id, confidence_id, occurrence_count) joins nodes on src_hash=node_hash and dst_hash=node_hash; resolution_coverage(path_id, line, span, expression_id, status, evidence_id, reason_id) joins coverage_reasons(reason_id, name) on reason_id and coverage_expressions(expression_id, expression) on expression_id; files(path, status, digest, size, language, is_test, generated, path_hash, file_role); doc_sections(doc_id, path, section_title, doc_type, content, invariants, referenced_symbols, is_invariant)."))
    } else {
        error
    }
}

/// SQLite's own classification of free text; the only owner deciding whether text is SQL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SqlStatementClass {
    /// Exactly one read-only query; carries that statement without its terminator.
    ReadOnly(String),
    /// Exactly one statement that writes, controls transactions, attaches, or returns no rows.
    Mutating,
    /// More than one statement.
    MultipleStatements,
    /// Empty or comment-only text.
    NotSql,
}

/// Classify `text` by preparing it with SQLite; `Err` when its first statement does not prepare.
pub(crate) fn classify_sql_statement(
    conn: &Connection,
    text: &str,
) -> rusqlite::Result<SqlStatementClass> {
    let mut batch = rusqlite::Batch::new(conn, text);
    let Some(first) = batch.next()? else {
        return Ok(SqlStatementClass::NotSql);
    };
    let statement = first
        .expanded_sql()
        .map(|sql| sql.trim_end().trim_end_matches(';').to_owned());
    let query = statement.filter(|sql| {
        first.readonly() && conn.prepare(&format!("SELECT * FROM ({sql}\n)")).is_ok()
    });
    drop(first);
    Ok(match (batch.next(), query) {
        (Ok(Some(_)) | Err(_), _) => SqlStatementClass::MultipleStatements,
        (Ok(None), Some(sql)) => SqlStatementClass::ReadOnly(sql),
        (Ok(None), None) => SqlStatementClass::Mutating,
    })
}

/// Execute one explicit read-only SQL statement with generation-aware pagination.
///
/// # Errors
///
/// Reports SQLite prepare errors with a schema hint and rejects writes and multiple statements.
pub(crate) fn sql_paged(conn: &Connection, sql: &str, options: &QueryOptions) -> Result<Value> {
    let statement =
        match classify_sql_statement(conn, sql).map_err(|e| sql_schema_hint(e.into()))? {
            SqlStatementClass::ReadOnly(statement) => statement,
            SqlStatementClass::Mutating => {
                bail!("write or administrative SQL is not allowed; query must be read-only")
            }
            SqlStatementClass::MultipleStatements => {
                bail!("exactly one SELECT or WITH statement is allowed")
            }
            SqlStatementClass::NotSql => bail!("sql operation requires a SELECT or WITH statement"),
        };
    Ok(
        json!({"rows":paging::query_opaque(conn, &statement, &[], options).map_err(sql_schema_hint)?, "ordering":"SQL order is preserved; include a deterministic ORDER BY for stable pagination."}),
    )
}

fn load_resolution_languages(
    conn: &Connection,
    path: &str,
    params: &[&dyn ToSql],
) -> Result<BTreeMap<String, ResolutionLanguageView>> {
    let resolved = CoverageStatus::Resolved.as_str();
    let ambiguous = CoverageStatus::Ambiguous.as_str();
    let unresolved = CoverageStatus::Unresolved.as_str();
    let external = CoverageStatus::External.as_str();
    let status_sums = format!(
        "sum(CASE WHEN c.status='{resolved}' THEN c.records ELSE 0 END) resolved,sum(CASE WHEN c.status='{ambiguous}' THEN c.records ELSE 0 END) ambiguous,sum(CASE WHEN c.status='{unresolved}' THEN c.records ELSE 0 END) unresolved,sum(CASE WHEN c.status='{external}' THEN c.records ELSE 0 END) external_imports"
    );
    let (language_sql, language_params): (String, &[&dyn ToSql]) = if path.is_empty() {
        (format!("SELECT c.language,{status_sums} FROM coverage_language_counts c WHERE {NON_GENERATED_COVERAGE_OWNER_SQL} GROUP BY c.language ORDER BY c.language LIMIT 100"), &[])
    } else {
        (format!("SELECT c.language,{status_sums} FROM (SELECT path_id FROM path_dictionary WHERE path=?1 OR (path>=?2 AND path<?3)) p JOIN coverage_language_counts c ON c.path_id=p.path_id WHERE {NON_GENERATED_COVERAGE_OWNER_SQL} GROUP BY c.language ORDER BY c.language LIMIT 100"), params)
    };
    let mut resolution_languages = BTreeMap::new();
    for (language, stats) in
        paging::query_typed_rows(conn, &language_sql, language_params, 100, |row| {
            let language: Option<String> = row.get(0)?;
            let resolved = row.get::<_, Option<i64>>(1)?.unwrap_or(0);
            let ambiguous = row.get::<_, Option<i64>>(2)?.unwrap_or(0);
            let unresolved = row.get::<_, Option<i64>>(3)?.unwrap_or(0);
            let external_imports = row.get::<_, Option<i64>>(4)?.unwrap_or(0);
            Ok((
                language,
                ResolutionLanguageView {
                    resolved: u64::try_from(resolved).unwrap_or(0),
                    ambiguous: u64::try_from(ambiguous).unwrap_or(0),
                    unresolved: u64::try_from(unresolved).unwrap_or(0),
                    external_imports: u64::try_from(external_imports).unwrap_or(0),
                },
            ))
        })?
    {
        if let Some(language) = language {
            resolution_languages.insert(language, stats);
        }
    }
    Ok(resolution_languages)
}

fn decode_resolution_row(
    row: &rusqlite::Row<'_>,
    start: usize,
    detail: Detail,
    has_cause: bool,
) -> rusqlite::Result<(SummaryResolutionRowView, Option<i64>)> {
    if detail == Detail::Full {
        let (cause, reason_id) = if has_cause {
            (row.get(start + 6)?, row.get(start + 7)?)
        } else {
            (None, row.get(start + 6)?)
        };
        Ok((
            SummaryResolutionRowView {
                path: row.get(start)?,
                line: row.get(start + 1)?,
                span: row.get(start + 2)?,
                expression: row.get::<_, Option<String>>(start + 3)?.unwrap_or_default(),
                status: row.get(start + 4)?,
                cause,
                reason: None,
                snippet: None,
                evidence: row.get(start + 5)?,
            },
            reason_id,
        ))
    } else {
        let (cause, reason_id) = if has_cause {
            (row.get(start + 3)?, row.get(start + 4)?)
        } else {
            (None, row.get(start + 3)?)
        };
        Ok((
            SummaryResolutionRowView {
                path: None,
                line: row.get(start)?,
                span: None,
                expression: row.get::<_, Option<String>>(start + 1)?.unwrap_or_default(),
                status: row.get(start + 2)?,
                cause,
                reason: None,
                snippet: None,
                evidence: None,
            },
            reason_id,
        ))
    }
}

fn line_snippet(source: &str, line: i64) -> Option<String> {
    let line_num = u64::try_from(line).ok().filter(|&n| n > 0)?;
    source
        .split_inclusive('\n')
        .nth(crate::models::json_usize(line_num - 1))
        .map(|l| l.trim_end_matches(['\r', '\n']))
        .map(|l| l[..acdd_core::format::json::utf8_floor_boundary(l, 512)].to_owned())
}

fn annotate_resolution_page(
    page: CodePageView<(SummaryResolutionRowView, Option<i64>)>,
    source: &str,
) -> CodePageView<SummaryResolutionRowView> {
    let items = page
        .items
        .into_iter()
        .map(|(mut row, reason_id)| {
            row.reason = Some(
                UnresolvedReason::from_id(reason_id.unwrap_or_default())
                    .as_str()
                    .to_owned(),
            );
            row.snippet = line_snippet(source, row.line);
            row
        })
        .collect();
    CodePageView {
        total: page.total,
        offset: page.offset,
        limit: page.limit,
        has_more: page.has_more,
        next_offset: page.next_offset,
        items,
        generation: page.generation,
    }
}

struct ExactFileDiagnostics {
    errors: CodePageView<SummaryErrorRowView>,
    parse_gaps: CodePageView<SummaryErrorRowView>,
    resolution: CodePageView<SummaryResolutionRowView>,
    external_imports: CodePageView<SummaryResolutionRowView>,
}

fn load_exact_file_diagnostics(
    conn: &Connection,
    path: &str,
    best_effort_json: &str,
    options: &QueryOptions,
) -> Result<ExactFileDiagnostics> {
    let unresolved = CoverageStatus::Unresolved.as_str();
    let ambiguous = CoverageStatus::Ambiguous.as_str();
    let external = CoverageStatus::External.as_str();
    let error_columns = if options.detail == Detail::Full {
        "e.path,e.line,e.end_line,e.message,0 AS message_truncated"
    } else {
        "e.path,e.line,e.end_line,substr(e.message,1,512) message,length(e.message)>512 message_truncated"
    };
    let decode_err =
        |row: &rusqlite::Row<'_>, start: usize| -> rusqlite::Result<SummaryErrorRowView> {
            Ok(SummaryErrorRowView {
                path: row.get(start)?,
                line: row.get(start + 1)?,
                end_line: row.get(start + 2)?,
                message: row.get(start + 3)?,
                message_truncated: row.get(start + 4)?,
            })
        };
    let errors = paging::query_typed_page(
        conn,
        &format!("SELECT {error_columns} FROM errors e LEFT JOIN files f ON f.path=e.path WHERE e.path=?1 AND COALESCE(f.language,'') NOT IN (SELECT value FROM json_each(?2)) ORDER BY e.line,e.end_line,e.message,e.rowid"),
        &[&path, &best_effort_json],
        options,
        decode_err,
    )?;
    let parse_gaps = paging::query_typed_page(
        conn,
        &format!("SELECT {error_columns} FROM errors e JOIN files f ON f.path=e.path WHERE e.path=?1 AND f.language IN (SELECT value FROM json_each(?2)) ORDER BY e.line,e.end_line,e.message,e.rowid"),
        &[&path, &best_effort_json],
        options,
        decode_err,
    )?;
    let resolution_sql = if options.detail == Detail::Full {
        format!("SELECT {},{} cause,cov.reason_id AS __reason FROM resolution_coverage cov WHERE cov.status IN('{unresolved}','{ambiguous}') AND cov.path_id=(SELECT path_id FROM path_dictionary WHERE path=?1) ORDER BY cov.line,cov.span,cov.expression_id,cov.status,cov.evidence_id", projection::coverage("cov", Detail::Full), resolution_cause_sql())
    } else {
        format!("SELECT cov.line,(SELECT expression FROM coverage_expressions WHERE expression_id=cov.expression_id) AS expression,cov.status,{} cause,cov.reason_id AS __reason FROM resolution_coverage cov WHERE cov.status IN('{unresolved}','{ambiguous}') AND cov.path_id=(SELECT path_id FROM path_dictionary WHERE path=?1) ORDER BY cov.line,cov.span,cov.expression_id,cov.status,cov.evidence_id", resolution_cause_sql())
    };
    let resolution_raw =
        paging::query_typed_page(conn, &resolution_sql, &[&path], options, |row, start| {
            decode_resolution_row(row, start, options.detail, true)
        })?;
    let external_sql = format!("SELECT {},cov.reason_id AS __reason FROM resolution_coverage cov WHERE cov.status='{external}' AND cov.path_id=(SELECT path_id FROM path_dictionary WHERE path=?1) ORDER BY cov.line,cov.span,cov.expression_id,cov.evidence_id", projection::coverage("cov", options.detail));
    let external_raw =
        paging::query_typed_page(conn, &external_sql, &[&path], options, |row, start| {
            decode_resolution_row(row, start, options.detail, false)
        })?;
    let workspace_root = read_metadata(conn, MetadataKey::WorkspaceRoot)?;
    let source = source::verified_source(conn, Path::new(&workspace_root), path)?;
    Ok(ExactFileDiagnostics {
        errors,
        parse_gaps,
        resolution: annotate_resolution_page(resolution_raw, &source),
        external_imports: annotate_resolution_page(external_raw, &source),
    })
}

struct WorkspaceSummaryTables {
    top_files: Vec<SummaryTopFileView>,
    resolution_statuses: Vec<ResolutionStatusCountView>,
    resolution_causes: Vec<ResolutionCauseCountView>,
    parse_error_languages: Vec<ParseErrorLanguageView>,
    parse_gap_languages: Vec<ParseErrorLanguageView>,
}

fn load_workspace_summary_tables(
    conn: &Connection,
    scope: &str,
    coverage_scope: &str,
    params: &[&dyn ToSql],
    best_effort_json: &str,
) -> Result<WorkspaceSummaryTables> {
    let unresolved = CoverageStatus::Unresolved.as_str();
    let ambiguous = CoverageStatus::Ambiguous.as_str();
    let mut err_params: Vec<&dyn ToSql> = params.to_vec();
    err_params.push(&best_effort_json);
    let err_scope = scope.replace("path", "e.path");
    let top_files = paging::query_typed_rows(
        conn,
        &format!("SELECT path,sum(parse_errors) parse_errors,sum(parse_gaps) parse_gaps,sum(unresolved) unresolved FROM (SELECT e.path,sum(CASE WHEN COALESCE(f.language,'') IN (SELECT value FROM json_each(?4)) THEN 0 ELSE 1 END) parse_errors,sum(CASE WHEN COALESCE(f.language,'') IN (SELECT value FROM json_each(?4)) THEN 1 ELSE 0 END) parse_gaps,0 unresolved FROM errors e LEFT JOIN files f ON f.path=e.path WHERE {err_scope} GROUP BY e.path UNION ALL SELECT p.path,0 parse_errors,0 parse_gaps,count(*) unresolved FROM resolution_coverage c JOIN path_dictionary p ON p.path_id=c.path_id WHERE c.status IN('{unresolved}','{ambiguous}') AND {coverage_scope} GROUP BY p.path) GROUP BY path ORDER BY sum(parse_errors)+sum(unresolved) DESC,sum(parse_gaps) DESC,path LIMIT 5"),
        &err_params,
        5,
        |row| {
            Ok(SummaryTopFileView {
                path: row.get(0)?,
                parse_errors: u64::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
                parse_gaps: u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
                unresolved: u64::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
            })
        },
    )?;
    let resolution_statuses = paging::query_typed_rows(
        conn,
        &format!("SELECT c.status,count(*) total FROM resolution_coverage c JOIN path_dictionary p ON p.path_id=c.path_id WHERE {coverage_scope} GROUP BY c.status ORDER BY c.status LIMIT 20"),
        params,
        20,
        |row| {
            Ok(ResolutionStatusCountView {
                status: row.get(0)?,
                total: u64::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
            })
        },
    )?;
    let resolution_causes = paging::query_typed_rows(
        conn,
        &format!("SELECT status,cause,count(*) total,count(DISTINCT path) affected_files FROM (SELECT p.path,cov.status,{} cause FROM resolution_coverage cov JOIN path_dictionary p ON p.path_id=cov.path_id WHERE cov.status IN('{unresolved}','{ambiguous}') AND {coverage_scope}) GROUP BY status,cause ORDER BY total DESC,status,cause", resolution_cause_sql()),
        params,
        20,
        |row| {
            Ok(ResolutionCauseCountView {
                status: row.get(0)?,
                cause: row.get(1)?,
                total: u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
                affected_files: u64::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
            })
        },
    )?;
    let parse_lang_sql = |predicate: &str| {
        format!("SELECT f.language,count(*) errors,count(DISTINCT e.path) affected_files FROM errors e JOIN files f ON f.path=e.path WHERE (?1='' OR e.path=?1 OR (e.path>=?2 AND e.path<?3)) AND {predicate} GROUP BY f.language ORDER BY errors DESC,f.language")
    };
    let decode_lang = |row: &rusqlite::Row<'_>| -> rusqlite::Result<ParseErrorLanguageView> {
        Ok(ParseErrorLanguageView {
            language: row.get::<_, Option<String>>(0)?.unwrap_or_default(),
            errors: u64::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
            affected_files: u64::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
        })
    };
    let parse_error_languages = paging::query_typed_rows(
        conn,
        &parse_lang_sql("COALESCE(f.language,'') NOT IN (SELECT value FROM json_each(?4))"),
        &err_params,
        100,
        decode_lang,
    )?;
    let parse_gap_languages = paging::query_typed_rows(
        conn,
        &parse_lang_sql("f.language IN (SELECT value FROM json_each(?4))"),
        &err_params,
        100,
        decode_lang,
    )?;
    Ok(WorkspaceSummaryTables {
        top_files,
        resolution_statuses,
        resolution_causes,
        parse_error_languages,
        parse_gap_languages,
    })
}

/// Runs a bounded path or workspace diagnostic summary with generation-aware pagination; never SQL.
///
/// # Errors
///
/// Rejects unindexed paths, stale generations, and result budget violations.
pub(crate) fn analyze_summary_paged(
    conn: &Connection,
    target: &str,
    include_cycles: Option<bool>,
    options: &QueryOptions,
) -> Result<SummaryAnalyzeView> {
    let generation = paging::generation(conn, options)?;
    let path = target.trim_end_matches('/');
    let (prefix, end) = path_bounds(path);
    let indexed_path: bool = path.is_empty()
        || conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM files WHERE status='indexed' AND (path=?1 OR (path>=?2 AND path<?3)))",
            rusqlite::params![path, prefix, end],
            |r| r.get(0),
        )?;
    if !indexed_path && matches!(path, "diagnostics" | "cycles") {
        bail!("analysis target '{path}' is interpreted as a path, not an analysis mode. Use target='' for workspace diagnostics; pass include_cycles=true to compute cycles for the workspace or a narrower indexed path");
    }
    if !indexed_path {
        bail!("PATH_NOT_INDEXED: '{path}' was not found in the indexed inventory");
    }
    let params: &[&dyn ToSql] = &[&path, &prefix, &end];
    let scope = "(?1='' OR path=?1 OR (path>=?2 AND path<?3))";
    let coverage_scope = "(?1='' OR p.path=?1 OR (p.path>=?2 AND p.path<?3))";
    let unresolved = CoverageStatus::Unresolved.as_str();
    let ambiguous = CoverageStatus::Ambiguous.as_str();
    let external = CoverageStatus::External.as_str();
    let best_effort_json =
        crate::languages::profile::language_profile::GrammarFidelity::best_effort_json()?;
    let err_scope = "(?1='' OR e.path=?1 OR (e.path>=?2 AND e.path<?3))";
    let err_params: &[&dyn ToSql] = &[&path, &prefix, &end, &best_effort_json];
    let total_errors = paging::count(
        conn,
        &format!("SELECT count(*) FROM errors e LEFT JOIN files f ON f.path=e.path WHERE {err_scope} AND COALESCE(f.language,'') NOT IN (SELECT value FROM json_each(?4))"),
        err_params,
    )?;
    let total_parse_gaps = paging::count(
        conn,
        &format!("SELECT count(*) FROM errors e JOIN files f ON f.path=e.path WHERE {err_scope} AND f.language IN (SELECT value FROM json_each(?4))"),
        err_params,
    )?;
    let total_unresolved = paging::count(
        conn,
        &format!("SELECT count(*) FROM resolution_coverage c JOIN path_dictionary p ON p.path_id=c.path_id WHERE c.status IN('{unresolved}','{ambiguous}') AND {coverage_scope}"),
        params,
    )?;
    let total_external_imports = paging::count(
        conn,
        &format!("SELECT coalesce(sum(c.records),0) FROM coverage_language_counts c JOIN path_dictionary p ON p.path_id=c.path_id WHERE c.status='{external}' AND {coverage_scope}"),
        params,
    )?;
    let exact_file: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM files WHERE status='indexed' AND path=?1)",
        [path],
        |r| r.get(0),
    )?;
    let public_surface_sql = format!(
        "{} SELECT {} FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE (?1='' OR p.path=?1 OR (p.path>=?2 AND p.path<?3)) AND n.is_test=0 AND n.generated=0 AND {} AND json_extract(n.details,'$.is_public')=1 AND NOT EXISTS(SELECT 1 FROM covered c WHERE c.node_hash=n.node_hash) ORDER BY p.path,n.line,n.id",
        crate::spectrum::traversal::verified_calls_covered_cte(),
        projection::nodes_with_path("n", options.detail, "p.path"),
        crate::store::schema::not_archived_sql("p.path"),
    );
    let untested_public_surface =
        paging::query_typed_page(conn, &public_surface_sql, params, options, |row, start| {
            decode_code_node_ref(row, start, options.detail)
        })?;
    let resolution_languages = load_resolution_languages(conn, path, params)?;
    let (exact, summary_tables) = if exact_file {
        (
            Some(load_exact_file_diagnostics(
                conn,
                path,
                &best_effort_json,
                options,
            )?),
            None,
        )
    } else {
        (
            None,
            Some(load_workspace_summary_tables(
                conn,
                scope,
                coverage_scope,
                params,
                &best_effort_json,
            )?),
        )
    };
    // Document diagnostics project the lint document-integrity findings.
    let doc_diagnostics: Option<CodePageView<SummaryDocDiagnosticView>> = if exact_file
        && (path.ends_with(".md") || path.ends_with(".mdx"))
    {
        let raw =
            crate::spectrum::lint::document_diagnostics_paged(conn, path, options, &generation)?;
        Some(serde_json::from_value(raw).context("decode doc_diagnostics page")?)
    } else {
        None
    };
    let cycles = if include_cycles.unwrap_or(false) {
        let raw = cycles::summary(conn, (!path.is_empty()).then_some(path))?;
        AnalyzeCyclesView::Computed(serde_json::from_value(raw).context("decode cycles summary")?)
    } else {
        AnalyzeCyclesView::Omitted(OmittedCyclesView {
            omitted: true,
            hint: "Pass include_cycles=true to compute cyclic dependencies.".to_owned(),
        })
    };
    let (
        top_files,
        resolution_statuses,
        resolution_causes,
        parse_error_languages,
        parse_gap_languages,
        cause_note,
        continuation_hint,
    ) = match summary_tables {
        Some(t) => (
            Some(t.top_files),
            Some(t.resolution_statuses),
            Some(t.resolution_causes),
            Some(t.parse_error_languages),
            (!t.parse_gap_languages.is_empty()).then_some(t.parse_gap_languages),
            Some("Causes classify recorded resolver evidence; inspect an exact file with detail='full' for evidence and parse error messages.".to_owned()),
            Some("Call code_map_analyze with an exact path from top_files to page its diagnostics.".to_owned()),
        ),
        None => (None, None, None, None, None, None, None),
    };
    let (errors, parse_gaps, resolution, external_imports) = match exact {
        Some(e) => (
            Some(e.errors),
            (e.parse_gaps.total > 0).then_some(e.parse_gaps),
            Some(e.resolution),
            Some(e.external_imports),
        ),
        None => (None, None, None, None),
    };
    Ok(SummaryAnalyzeView {
        target: target.to_owned(),
        scope: if exact_file { "file" } else { "summary" }.to_owned(),
        total_errors: total_errors as u64,
        total_parse_gaps: total_parse_gaps as u64,
        total_unresolved: total_unresolved as u64,
        total_external_imports: total_external_imports as u64,
        untested_public_surface,
        resolution_languages,
        cycles,
        generation,
        top_files,
        resolution_statuses,
        resolution_causes,
        parse_error_languages,
        parse_gap_languages,
        cause_note,
        continuation_hint,
        errors,
        parse_gaps,
        resolution,
        external_imports,
        doc_diagnostics,
    })
}

/// SQL expression naming the canonical `UnresolvedReason` of coverage alias `cov` from `reason_id`;
/// unknown ids read as `unclassified`, matching `UnresolvedReason::from_id`.
pub(super) fn resolution_cause_sql() -> String {
    let arms: String = UnresolvedReason::ALL
        .iter()
        .map(|reason| format!(" WHEN {} THEN '{}'", reason.id(), reason.as_str()))
        .collect();
    format!(
        "CASE cov.reason_id{arms} ELSE '{}' END",
        UnresolvedReason::Unclassified.as_str()
    )
}
