use super::super::paging;
use super::projection;
use super::selectors::select_detail_with_path;
use super::sql::rows;
use super::types::{ExplainDirection, ExplainOptions};
use crate::models::tags::EdgeKind;
use acdd_core::response::{Detail, QueryOptions};
use anyhow::{Context, Result};
use rusqlite::{Connection, ToSql};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Deserialize, Serialize)]
struct DirectedEdgeDto<'a> {
    #[serde(skip_deserializing)]
    direction: &'a str,
    #[serde(flatten)]
    fields: BTreeMap<String, Value>,
}

/// Inspects symbols matching path or symbol selector with paging options.
pub fn inspect_paged_with_path(
    conn: &Connection,
    selector: &str,
    path: Option<&str>,
    show_doc: bool,
    options: &QueryOptions,
) -> Result<Value> {
    let generation = paging::generation(conn, options)?;
    let node = select_detail_with_path(conn, selector, path, options.detail)?;
    let id = node["id"].as_str().context("invalid node id")?;
    let mut documents = if show_doc {
        paging::query(
            conn,
            &format!(
                "SELECT {} FROM doc_sections d JOIN nodes dn ON dn.id=d.doc_id JOIN edges e ON e.dst_hash=dn.node_hash WHERE e.src_hash=?1 AND e.kind='{}' ORDER BY d.is_invariant DESC,d.path,d.doc_id",
                projection::docs("d", options.detail),
                EdgeKind::ReferencesDoc.as_str(),
            ),
            &[&crate::models::stable_hash64(id)],
            options,
        )?
    } else {
        paging::value(Vec::new(), 0, options, &generation)
    };
    if documents["total"] == 0 {
        documents = json!({"total": 0});
    }
    let path = node["path"].as_str().context("invalid node path")?;
    let line = node["line"].as_i64().context("invalid start line")?;
    let end_line = node["end_line"].as_i64().context("invalid end line")?;
    let scope: &[&dyn ToSql] = &[&path, &line, &end_line];
    let mut coverage = paging::query(
        conn,
        &format!(
            "SELECT {} FROM resolution_coverage cov WHERE cov.path_id=(SELECT path_id FROM path_dictionary WHERE path=?1) AND cov.line BETWEEN ?2 AND ?3 ORDER BY cov.line,cov.span,cov.expression_id,cov.status,cov.evidence_id",
            projection::coverage("cov", options.detail)
        ),
        scope,
        options,
    )?;
    coverage["statuses"] = json!(rows(
        conn,
        "SELECT status,count(*) total FROM resolution_coverage WHERE path_id=(SELECT path_id FROM path_dictionary WHERE path=?1) AND line BETWEEN ?2 AND ?3 GROUP BY status ORDER BY status",
        scope,
        20
    )?);
    if options.detail == Detail::Compact {
        coverage["detail_hint"] = json!("detail='full' includes per-reference evidence; statuses count the entire selected scope.");
    }
    Ok(json!({"node":node, "documents":documents, "coverage":coverage, "generation":generation}))
}

/// Explains symbol relationships with path filtering and paging options.
pub(crate) fn explain_with_path_options(
    conn: &Connection,
    selector: &str,
    path: Option<&str>,
    request: &ExplainOptions<'_>,
) -> Result<Value> {
    let show_doc = request.show_doc;
    let options = request.page;
    let result = inspect_paged_with_path(conn, selector, path, show_doc, options)?;
    let id = result["node"]["id"]
        .as_str()
        .context("invalid node id")?
        .to_owned();
    let node_hash = crate::models::stable_hash64(&id);
    let mut result = result;
    populate_edge_relations(conn, &mut result, node_hash, request.direction, options)?;
    Ok(result)
}

pub(crate) fn annotate_edge_direction(page: &mut Value, direction: &str) {
    if let Some(items) = page["items"].as_array_mut() {
        for item in items {
            let Ok(edge) = serde_json::from_value::<DirectedEdgeDto<'_>>(item.clone()) else {
                continue;
            };
            let directed = DirectedEdgeDto {
                direction,
                fields: edge.fields,
            };
            if let Ok(encoded) = serde_json::to_value(directed) {
                *item = encoded;
            }
        }
    }
}

pub(crate) fn populate_edge_relations(
    conn: &Connection,
    result: &mut Value,
    node_hash: i64,
    direction: ExplainDirection,
    options: &QueryOptions,
) -> Result<()> {
    for (include, key, filter_col, order_col, dir_label) in [
        (
            direction.includes_incoming(),
            "incoming",
            "dst_hash",
            "src_hash",
            "inbound",
        ),
        (
            direction.includes_outgoing(),
            "outgoing",
            "src_hash",
            "dst_hash",
            "outbound",
        ),
    ] {
        if include {
            let mut page = paging::query(
                conn,
                &format!(
                    "SELECT {} FROM edges e WHERE e.{filter_col}=?1 ORDER BY e.kind,e.{order_col},e.path_id,e.line",
                    projection::edges("e", options.detail)
                ),
                &[&node_hash],
                options,
            )?;
            annotate_edge_direction(&mut page, dir_label);
            result[key] = page;
        } else {
            let total = paging::count(
                conn,
                &format!("SELECT count(*) FROM edges WHERE {filter_col}=?1"),
                &[&node_hash],
            )?;
            result[key] = json!({
                "total": total,
                "omitted": true,
                "hint": format!("Pass direction='{key}' to page {key} edges.")
            });
        }
    }
    for (key, id_alias, join_col, filter_col) in [
        ("implementors", "src_public_id", "src_hash", "dst_hash"),
        ("implements", "dst_public_id", "dst_hash", "src_hash"),
    ] {
        let items = rows(
            conn,
            &format!(
                "SELECT n.id AS {id_alias},e.kind,p.path,e.line,v.evidence,n.name,n.kind AS node_kind \
                 FROM edges e JOIN nodes n ON n.node_hash=e.{join_col} \
                 JOIN path_dictionary p ON p.path_id=e.path_id \
                 JOIN coverage_evidence v ON v.evidence_id=e.evidence_id \
                 WHERE e.{filter_col}=?1 AND e.kind IN('{implements}','{overrides}','{extends}') \
                 ORDER BY p.path,e.line",
                implements = EdgeKind::Implements.as_str(),
                overrides = EdgeKind::Overrides.as_str(),
                extends = EdgeKind::Extends.as_str(),
            ),
            &[&node_hash],
            50,
        )?;
        if !items.is_empty() {
            result[key] = json!(items);
        }
    }
    result["direction"] = json!(direction.as_str());
    Ok(())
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
