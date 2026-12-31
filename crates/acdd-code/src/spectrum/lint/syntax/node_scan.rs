//! Path-scoped scans over persisted nodes, shared by the syntax lint evaluators.

use super::super::types::LintIndexData;
use crate::store::reader::selectors::path_bounds;
use anyhow::Result;
use rusqlite::{Connection, Row, ToSql};
use serde_json::Value;

/// Visits each non-generated node in the lint scope matching `predicate`, which reads `bound` as `?4`.
/// The row holds `n.end_line` at 3 and `n.details` at 4.
pub(crate) fn for_each_node_in_scope(
    conn: &Connection,
    index: &LintIndexData,
    predicate: &'static str,
    bound: &dyn ToSql,
    mut on_node: impl FnMut(&str, &str, usize, &Row<'_>) -> Result<()>,
) -> Result<()> {
    let prefix_target = index.scope.exact_prefix().unwrap_or("");
    let (lower, upper) = path_bounds(prefix_target);
    let mut stmt = conn.prepare(&format!(
        "SELECT n.qualname, p.path, n.line, n.end_line, n.details
         FROM nodes n
         JOIN path_dictionary p ON p.path_id = n.path_id
         WHERE n.generated = 0 AND {predicate}
           AND (?1 = '' OR p.path = ?1 OR (p.path >= ?2 AND p.path < ?3))
         ORDER BY p.path, n.line, n.id"
    ))?;
    let mut rows = stmt.query(rusqlite::params![prefix_target, lower, upper, bound])?;
    while let Some(row) = rows.next()? {
        let (qualname, path): (String, String) = (row.get(0)?, row.get(1)?);
        if index.file_role(&path).is_archive() || !index.scope.in_scope(&path) {
            continue;
        }
        let line = crate::models::sql_usize(row.get::<_, i64>(2)?, 1);
        on_node(&qualname, &path, line, row)?;
    }
    Ok(())
}

/// Visits each production callable or type in the lint scope whose persisted details mention `detail_key`.
pub(crate) fn for_each_prod_node_with_detail_key<F>(
    conn: &Connection,
    index: &LintIndexData,
    detail_key: &str,
    mut on_node: F,
) -> Result<()>
where
    F: FnMut(&str, &str, usize, &Value),
{
    let pat = format!("%{detail_key}%");
    for_each_node_in_scope(
        conn,
        index,
        "n.is_test = 0 AND n.kind NOT IN ('module', 'file') AND n.details LIKE ?4",
        &pat,
        |qualname, path, line, row| {
            if !index.is_test_location(path, line) {
                let details_raw: String = row.get(4)?;
                if let Ok(details) = serde_json::from_str::<Value>(&details_raw) {
                    on_node(qualname, path, line, &details);
                }
            }
            Ok(())
        },
    )
}
