pub use crate::store::paging::rows;
pub(crate) use crate::store::paging::QueryBudget;
#[cfg(test)]
pub(super) use crate::store::paging::{rows_with_mode, rows_with_mode_and_bytes};

/// Predicate over `coverage_language_counts c` that excludes generated owners from resolution-health totals.
pub(crate) const NON_GENERATED_COVERAGE_OWNER_SQL: &str = "c.path_id NOT IN (SELECT gp.path_id FROM path_dictionary gp JOIN files gf ON gf.path=gp.path WHERE gf.generated=1)";

/// The one reader of dependencies without an indexed target, for use in a `FROM` clause: every coverage row that did
/// not resolve, one row per `(owner_id, symbol, resolution)`. The `dependencies` table stores resolved targets only.
pub(crate) const UNRESOLVED_DEPENDENCIES_SQL: &str = "(SELECT DISTINCT rc.path_id AS owner_id, ce.expression AS symbol, 'unresolved' AS kind, rc.status AS resolution FROM resolution_coverage rc JOIN coverage_expressions ce ON ce.expression_id=rc.expression_id WHERE rc.status<>'resolved')";

/// Runs `statement` and groups the mapped `(group_key, item)` rows, keeping at most `cap` items per group in row order.
pub(crate) fn capped_groups<V>(
    statement: &mut rusqlite::Statement<'_>,
    params: impl rusqlite::Params,
    cap: usize,
    map_row: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<(String, V)>,
) -> anyhow::Result<std::collections::BTreeMap<String, Vec<V>>> {
    let mut grouped: std::collections::BTreeMap<String, Vec<V>> = std::collections::BTreeMap::new();
    for row in statement.query_map(params, map_row)? {
        let (key, item) = row?;
        let list = grouped.entry(key).or_default();
        if list.len() < cap {
            list.push(item);
        }
    }
    Ok(grouped)
}
