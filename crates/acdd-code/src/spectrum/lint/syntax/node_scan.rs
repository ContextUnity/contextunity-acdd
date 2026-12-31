//! Path-scoped scans over persisted nodes, shared by the syntax lint evaluators.

use super::super::types::LintIndexData;
use crate::store::lattice::view::ScopedLintNodeFilter;
use crate::store::lattice::LintLattice;
use crate::store::reader::selectors::path_bounds;
use anyhow::Result;
use serde_json::Value;

/// Visits each non-generated node in the lint scope matching `filter`.
pub(crate) fn for_each_node_in_scope(
    lattice: &dyn LintLattice,
    index: &LintIndexData,
    filter: ScopedLintNodeFilter<'_>,
    mut on_node: impl FnMut(&str, &str, usize, usize, &str) -> Result<()>,
) -> Result<()> {
    let prefix_target = index.scope.exact_prefix().unwrap_or("");
    let (lower, upper) = path_bounds(prefix_target);
    for (qualname, path, line, end_line, details_raw) in
        lattice.lint_scoped_nodes(prefix_target, &lower, &upper, filter)?
    {
        if index.file_role(&path).is_archive() || !index.scope.in_scope(&path) {
            continue;
        }
        on_node(
            &qualname,
            &path,
            crate::models::sql_usize(line, 1),
            crate::models::sql_usize(end_line, 1),
            &details_raw,
        )?;
    }
    Ok(())
}

/// Visits each production callable or type in the lint scope whose persisted details mention `detail_key`.
pub(crate) fn for_each_prod_node_with_detail_key<F>(
    lattice: &dyn LintLattice,
    index: &LintIndexData,
    detail_key: &str,
    mut on_node: F,
) -> Result<()>
where
    F: FnMut(&str, &str, usize, &Value),
{
    let pat = format!("%{detail_key}%");
    for_each_node_in_scope(
        lattice,
        index,
        ScopedLintNodeFilter::ProdWithDetail(&pat),
        |qualname, path, line, _end_line, details_raw| {
            if !index.is_test_location(path, line) {
                if let Ok(details) = serde_json::from_str::<Value>(details_raw) {
                    on_node(qualname, path, line, &details);
                }
            }
            Ok(())
        },
    )
}
