//! Test-code scope facts shared by duplicate detection, signature diffs, and lint: inline test spans and file roles.

use crate::models::{details::NodeDetailFlags, tags::NodeKind, Facts, Node};
use crate::semantic::typed_facts::TypedFacts;
use crate::store::reader::selectors::path_bounds;
use acdd_core::contracts::facts::FileRole;
use acdd_core::file_roles::{classify_path, is_test_line, TestLineSpans};
use anyhow::Result;
use rusqlite::Connection;
use std::collections::HashMap;

/// Inclusive line span of a node that is test code (`is_test` or `#[cfg(test)]`), starting at its outer attributes:
/// the one test-span rule.
pub(crate) fn test_span(
    is_test: bool,
    details: &NodeDetailFlags,
    line: usize,
    end_line: usize,
) -> Option<(usize, usize)> {
    (is_test || details.has_cfg_test).then(|| {
        let start = line.saturating_sub(details.attribute_lines).max(1);
        (start, end_line.max(line).max(1))
    })
}

/// Inclusive inline test spans of extracted `nodes`: the node rule shared by persisted and in-memory spans.
pub(crate) fn node_test_spans(nodes: &[crate::models::Node]) -> Vec<(usize, usize)> {
    nodes
        .iter()
        .filter_map(|n| {
            let flags = NodeDetailFlags::from_value(&n.details);
            test_span(n.is_test, &flags, n.line, n.end_line)
        })
        .collect()
}

/// Syntax-intrinsic inline test line spans of one in-memory source; callers own the whole-file role, so the
/// source is extracted as production and path conventions never mark it test.
pub fn source_test_spans(path: &str, language: &str, source: &str) -> Result<Vec<(usize, usize)>> {
    let registry =
        crate::languages::dependency_registry::DependencyRegistry::bundled_framework_rules();
    let typed = crate::ast::default_extractor().extract_typed_with_registry(
        path,
        language,
        source,
        acdd_core::contracts::facts::FileRole::Production,
        registry,
    )?;
    Ok(node_test_spans(&typed.facts.nodes))
}

/// Inclusive test line spans per path, loaded from the persisted nodes: the one span provider.
pub(crate) fn load_test_line_spans(conn: &Connection) -> Result<TestLineSpans> {
    let mut spans = TestLineSpans::new();
    let mut stmt = conn.prepare(
        "SELECT p.path, n.line, n.end_line, n.is_test, n.details
         FROM nodes n
         JOIN path_dictionary p ON p.path_id = n.path_id
         WHERE n.is_test != 0 OR n.details LIKE '%cfg(%test%'",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(0)?;
        let flags = NodeDetailFlags::from_json(&row.get::<_, String>(4)?);
        let (line, end_line) = (row.get::<_, i64>(1)?, row.get::<_, i64>(2)?);
        if let Some(span) = test_span(
            row.get::<_, i64>(3)? != 0,
            &flags,
            crate::models::sql_usize(line, 0),
            crate::models::sql_usize(end_line, 0),
        ) {
            spans.entry(path).or_default().push(span);
        }
    }
    Ok(spans)
}

/// Persisted `files.file_role` per indexed path; paths absent from it are live files classified by `classify_path`.
#[derive(Default)]
pub struct FileRoles(HashMap<String, FileRole>);

impl FileRoles {
    pub(crate) fn load(conn: &Connection) -> Result<Self> {
        let mut stmt =
            conn.prepare("SELECT path, file_role FROM files WHERE status = 'indexed'")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.map(|row| {
            let (path, role) = row?;
            Ok((path, FileRole::parse(&role).unwrap_or_default()))
        })
        .collect::<Result<_>>()
        .map(Self)
    }

    pub(crate) fn role(&self, path: &str) -> FileRole {
        self.0
            .get(path)
            .copied()
            .unwrap_or_else(|| classify_path(path))
    }

    /// Whether a non-empty lint `scope` is test code: every indexed file under it has a test role; built-in path
    /// conventions decide only when no indexed file matches.
    pub(crate) fn scope_is_test(&self, scope: &str) -> bool {
        if scope.is_empty() {
            return false;
        }
        let (lower, upper) = path_bounds(scope);
        let mut under = self
            .0
            .iter()
            .filter(|(path, _)| *path == scope || (**path >= lower && **path < upper))
            .peekable();
        if under.peek().is_none() {
            return classify_path(scope).is_test();
        }
        under.all(|(_, role)| role.is_test())
    }
}

/// Test scope encoded in the extracted facts: node test flags carry the effective file role applied at extraction.
pub(crate) fn compute_test_scope(typed: &TypedFacts) -> (bool, Vec<(usize, usize)>) {
    let mut test_spans = Vec::new();
    let mut non_module_total = 0usize;
    let mut non_module_test = 0usize;
    for node in &typed.facts.nodes {
        if node.kind != NodeKind::Module {
            non_module_total += 1;
            if node.is_test {
                non_module_test += 1;
            }
        }
        if let Some(span) = test_span(
            node.is_test,
            &NodeDetailFlags::from_value(&node.details),
            node.line,
            node.end_line,
        ) {
            test_spans.push(span);
        }
    }
    (
        non_module_total > 0 && non_module_total == non_module_test,
        test_spans,
    )
}
/// Canonical public non-test callables of a file: the surface the public-signature diff compares.
pub fn public_callable_nodes<'a, 'b>(
    facts: &'a Facts,
    file_is_test: bool,
    test_spans: &'b [(usize, usize)],
) -> impl Iterator<Item = &'a Node> + use<'a, 'b> {
    facts.nodes.iter().filter(move |node| {
        matches!(node.kind, NodeKind::Function | NodeKind::Method)
            && !node.is_test
            && !is_test_line(test_spans, file_is_test, node.line)
            && NodeDetailFlags::from_value(&node.details).is_public
    })
}

/// A declaration that extends a file's production lines unless it starts inside an inline test span.
pub(crate) fn is_prod_extent_node(is_test: bool, generated: bool, kind: &str) -> bool {
    !is_test && !generated && !matches!(kind, "module" | "file")
}

/// The `syntax.file_prod_lines_exceeded` metric of the indexed files at or under each of `prefixes` (`""` = the
/// workspace), shared by lint, analyze, and pre-edit headroom: the last line of a production declaration outside
/// inline test spans; test, documentation, and archive files have none.
pub(crate) fn prod_max_end_by_path(
    conn: &Connection,
    prefixes: &[&str],
) -> Result<std::collections::BTreeMap<String, usize>> {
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
    type LineRanges = Vec<(usize, usize)>;
    let mut files: std::collections::BTreeMap<String, (String, LineRanges, LineRanges)> =
        std::collections::BTreeMap::new();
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
        spans.extend(flags.and_then(|f| test_span(is_test, &f, line, end_line)));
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
                .filter(|(line, _)| !is_test_line(&spans, false, *line));
            Some((path, prod.map(|(_, end)| end).max()?))
        })
        .collect())
}
