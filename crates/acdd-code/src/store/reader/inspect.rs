use super::super::paging;
use super::projection::{self, parse_json_string_vec};
use super::selectors::select_detail_with_path;
use super::types::{ExplainDirection, ExplainOptions};
use crate::models::tags::EdgeKind;
use acdd_core::ports::code_client::common::{CodeNodeRefView, DirectedEdgeView};
use acdd_core::ports::code_client::nav::{
    CodeExplainDirection, EmptyDocumentsView, ExplainRelationView, InspectCoverageRowView,
    InspectCoverageStatusView, InspectCoverageView, InspectDocumentView, InspectDocumentsView,
    OmittedRelationView,
};
use acdd_core::response::{Detail, QueryOptions};
use anyhow::{Context, Result};
use rusqlite::{Connection, Row, ToSql};

/// Typed base inspection payload returned by [`inspect_paged_with_path`].
#[derive(Debug, Clone, PartialEq)]
pub struct InspectBase {
    pub node: CodeNodeRefView,
    pub documents: InspectDocumentsView,
    pub coverage: Option<InspectCoverageView>,
    pub generation: String,
}

/// Typed base explain payload returned by [`explain_with_path_options`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ExplainBase {
    pub generation: String,
    pub direction: CodeExplainDirection,
    pub node: CodeNodeRefView,
    pub documents: InspectDocumentsView,
    pub incoming: ExplainRelationView,
    pub outgoing: ExplainRelationView,
    pub coverage: Option<InspectCoverageView>,
}

fn decode_inspect_document(
    row: &Row<'_>,
    start: usize,
    detail: Detail,
) -> rusqlite::Result<InspectDocumentView> {
    if detail == Detail::Full {
        let size_raw: i64 = row.get(start + 8)?;
        Ok(InspectDocumentView {
            doc_key: row.get(start)?,
            path: row.get(start + 1)?,
            section_title: row.get(start + 2)?,
            doc_type: row.get(start + 3)?,
            content: row.get(start + 4)?,
            invariants: parse_json_string_vec(row.get(start + 5)?),
            referenced_symbols: parse_json_string_vec(row.get(start + 6)?),
            mtime: row.get(start + 7)?,
            size: u64::try_from(size_raw.max(0)).unwrap_or(0),
            is_invariant: row.get(start + 9)?,
        })
    } else {
        let size_raw: i64 = row.get(start + 4)?;
        Ok(InspectDocumentView {
            doc_key: row.get(start)?,
            path: row.get(start + 1)?,
            section_title: row.get(start + 2)?,
            doc_type: row.get(start + 3)?,
            content: None,
            invariants: Vec::new(),
            referenced_symbols: Vec::new(),
            mtime: None,
            size: u64::try_from(size_raw.max(0)).unwrap_or(0),
            is_invariant: row.get(start + 5)?,
        })
    }
}

fn decode_coverage_row(
    row: &Row<'_>,
    start: usize,
    detail: Detail,
) -> rusqlite::Result<InspectCoverageRowView> {
    if detail == Detail::Full {
        Ok(InspectCoverageRowView {
            path: row.get(start)?,
            line: row.get(start + 1)?,
            span: row.get(start + 2)?,
            expression: row.get(start + 3)?,
            status: row.get(start + 4)?,
            evidence: row.get(start + 5)?,
            reason: None,
            cause: None,
        })
    } else {
        Ok(InspectCoverageRowView {
            path: None,
            line: row.get(start)?,
            span: None,
            expression: row.get(start + 1)?,
            status: row.get(start + 2)?,
            evidence: None,
            reason: None,
            cause: None,
        })
    }
}

fn decode_directed_edge(
    row: &Row<'_>,
    start: usize,
    detail: Detail,
    dir_label: &str,
) -> rusqlite::Result<DirectedEdgeView> {
    let (evidence, confidence, occurrence_count) = if detail == Detail::Full {
        (
            row.get(start + 5)?,
            row.get(start + 6)?,
            row.get(start + 7)?,
        )
    } else {
        (None, row.get(start + 5)?, row.get(start + 6)?)
    };
    Ok(DirectedEdgeView {
        src_symbol: row.get(start)?,
        dst_symbol: row.get(start + 1)?,
        src_name: None,
        dst_name: None,
        kind: row.get(start + 2)?,
        path: row.get(start + 3)?,
        line: row.get(start + 4)?,
        confidence,
        occurrence_count,
        direction: Some(dir_label.to_owned()),
        evidence,
    })
}

pub(crate) fn load_inspect_documents(
    conn: &Connection,
    node_id: &str,
    show_doc: bool,
    options: &QueryOptions,
) -> Result<InspectDocumentsView> {
    if !show_doc {
        return Ok(InspectDocumentsView::Empty(EmptyDocumentsView { total: 0 }));
    }
    let detail = options.detail;
    let page = paging::query_typed_page(
        conn,
        &format!(
            "SELECT {} FROM doc_sections d JOIN nodes dn ON dn.id=d.doc_id JOIN edges e ON e.dst_hash=dn.node_hash WHERE e.src_hash=?1 AND e.kind='{}' ORDER BY d.is_invariant DESC,d.path,d.doc_id",
            projection::docs("d", detail),
            EdgeKind::ReferencesDoc.as_str(),
        ),
        &[&crate::models::stable_hash64(node_id)],
        options,
        |row, start| decode_inspect_document(row, start, detail),
    )?;
    if page.total == 0 {
        Ok(InspectDocumentsView::Empty(EmptyDocumentsView { total: 0 }))
    } else {
        Ok(InspectDocumentsView::Paged(page))
    }
}

/// Inspects symbols matching path or symbol selector with paging options.
pub fn inspect_paged_with_path(
    conn: &Connection,
    selector: &str,
    path: Option<&str>,
    show_doc: bool,
    options: &QueryOptions,
) -> Result<InspectBase> {
    let generation = paging::generation(conn, options)?;
    let node = select_detail_with_path(conn, selector, path, options.detail)?;
    let documents = load_inspect_documents(conn, &node.id, show_doc, options)?;
    let end_line = node.end_line.context("invalid end line")?;
    let scope: &[&dyn ToSql] = &[&node.path, &node.line, &end_line];
    let detail = options.detail;
    let cov_page = paging::query_typed_page(
        conn,
        &format!(
            "SELECT {} FROM resolution_coverage cov WHERE cov.path_id=(SELECT path_id FROM path_dictionary WHERE path=?1) AND cov.line BETWEEN ?2 AND ?3 ORDER BY cov.line,cov.span,cov.expression_id,cov.status,cov.evidence_id",
            projection::coverage("cov", detail)
        ),
        scope,
        options,
        |row, start| decode_coverage_row(row, start, detail),
    )?;
    let statuses = paging::query_typed_rows(
        conn,
        "SELECT status,count(*) total FROM resolution_coverage WHERE path_id=(SELECT path_id FROM path_dictionary WHERE path=?1) AND line BETWEEN ?2 AND ?3 GROUP BY status ORDER BY status",
        scope,
        20,
        |row| {
            Ok(InspectCoverageStatusView {
                status: row.get(0)?,
                total: row.get(1)?,
            })
        },
    )?;
    let detail_hint = (detail == Detail::Compact).then(|| {
        "detail='full' includes per-reference evidence; statuses count the entire selected scope."
            .to_owned()
    });
    let coverage = InspectCoverageView {
        total: cov_page.total,
        offset: cov_page.offset,
        limit: cov_page.limit,
        has_more: cov_page.has_more,
        next_offset: cov_page.next_offset,
        items: cov_page.items,
        generation: cov_page.generation,
        statuses,
        detail_hint,
    };
    Ok(InspectBase {
        node,
        documents,
        coverage: Some(coverage),
        generation,
    })
}

struct EdgeDirectionSpec {
    key: &'static str,
    filter_col: &'static str,
    order_col: &'static str,
    dir_label: &'static str,
}

fn load_direction_relation(
    conn: &Connection,
    node_hash: i64,
    include: bool,
    spec: EdgeDirectionSpec,
    options: &QueryOptions,
) -> Result<ExplainRelationView> {
    if include {
        let detail = options.detail;
        let page = paging::query_typed_page(
            conn,
            &format!(
                "SELECT {} FROM edges e WHERE e.{}=?1 ORDER BY e.kind,e.{},e.path_id,e.line",
                projection::edges("e", detail),
                spec.filter_col,
                spec.order_col,
            ),
            &[&node_hash],
            options,
            |row, start| decode_directed_edge(row, start, detail, spec.dir_label),
        )?;
        Ok(ExplainRelationView::Paged(page))
    } else {
        let total = paging::count(
            conn,
            &format!("SELECT count(*) FROM edges WHERE {}=?1", spec.filter_col),
            &[&node_hash],
        )? as u64;
        Ok(ExplainRelationView::Omitted(OmittedRelationView {
            total,
            omitted: true,
            hint: format!("Pass direction='{}' to page {} edges.", spec.key, spec.key),
        }))
    }
}

pub(crate) fn load_edge_relations(
    conn: &Connection,
    node_hash: i64,
    direction: ExplainDirection,
    options: &QueryOptions,
) -> Result<(ExplainRelationView, ExplainRelationView)> {
    let incoming = load_direction_relation(
        conn,
        node_hash,
        direction.includes_incoming(),
        EdgeDirectionSpec {
            key: "incoming",
            filter_col: "dst_hash",
            order_col: "src_hash",
            dir_label: "inbound",
        },
        options,
    )?;
    let outgoing = load_direction_relation(
        conn,
        node_hash,
        direction.includes_outgoing(),
        EdgeDirectionSpec {
            key: "outgoing",
            filter_col: "src_hash",
            order_col: "dst_hash",
            dir_label: "outbound",
        },
        options,
    )?;
    Ok((incoming, outgoing))
}

/// Explains symbol relationships with path filtering and paging options.
pub(crate) fn explain_with_path_options(
    conn: &Connection,
    selector: &str,
    path: Option<&str>,
    request: &ExplainOptions<'_>,
) -> Result<ExplainBase> {
    let base = inspect_paged_with_path(conn, selector, path, request.show_doc, request.page)?;
    let node_hash = crate::models::stable_hash64(&base.node.id);
    let (incoming, outgoing) =
        load_edge_relations(conn, node_hash, request.direction, request.page)?;
    Ok(ExplainBase {
        generation: base.generation,
        direction: request.direction.to_wire(),
        node: base.node,
        documents: base.documents,
        incoming,
        outgoing,
        coverage: base.coverage,
    })
}

/// Reads persisted non-indexed skipped file rows from `files` in path order.
pub(crate) fn skipped_files(
    conn: &rusqlite::Connection,
) -> anyhow::Result<Vec<crate::scanner::SkippedFile>> {
    skipped_files_from(conn, "files")
}

/// Reads persisted non-indexed skipped file rows from a qualified `files` table.
pub(crate) fn skipped_files_from(
    conn: &rusqlite::Connection,
    table: &str,
) -> anyhow::Result<Vec<crate::scanner::SkippedFile>> {
    use acdd_core::contracts::facts::{FileRole, FileStatus};
    let sql = format!(
        "SELECT path, status, size, COALESCE(language, ''), file_role FROM {table} WHERE status != 'indexed' ORDER BY path"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    let mut skipped = Vec::new();
    for row in rows {
        let (path, status, size, language, role) = row?;
        let Some(reason) = FileStatus::parse(&status).and_then(FileStatus::skip_reason) else {
            continue;
        };
        let is_doc = crate::scanner::is_doc_language(&language);
        skipped.push(crate::scanner::SkippedFile {
            path,
            bytes: u64::try_from(size.max(0)).unwrap_or(0),
            mtime_ns: 0,
            identity: [0; 3],
            language,
            is_doc,
            role: FileRole::parse(&role).unwrap_or_default(),
            reason,
        });
    }
    Ok(skipped)
}
