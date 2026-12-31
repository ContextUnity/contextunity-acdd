//! Typed SQLite implementations of [`LintLattice`] queries for `spectrum/lint/`.

use super::super::view::{
    LintLattice, RawAnalysisGapSpan, RawCallOccurrence, RawDocClaimTarget, RawErrorHandling,
    RawExternalCoverage, RawHomonym, RawLintEdge, RawLintFile, RawLintNode, RawScopedLintNode,
    RawStubExclusion, RawStubParam, RawSyntaxError, ScopedLintNodeFilter,
};
use super::types::{OwnedSqliteLattice, SqliteLattice};
use crate::models::details::NodeDetailKey;
use crate::models::tags::{CoverageStatus, EdgeKind, NodeKind};
use crate::store::reader::sql::UNRESOLVED_DEPENDENCIES_SQL;
use crate::store::schema::not_archived_sql;
use acdd_core::contracts::facts::{FileRole, FileStatus, UnresolvedReason};
use anyhow::Result;
use rusqlite::Connection;
use std::collections::HashSet;

impl LintLattice for SqliteLattice<'_> {
    fn lint_indexed_files(&self) -> Result<Vec<RawLintFile>> {
        #[cfg(test)]
        super::tests::record_lint_files_read_budget(self.0);
        let mut stmt = self.0.prepare(
            "SELECT path, language, file_role, digest FROM files WHERE status='indexed' ORDER BY path",
        )?;
        let rows = stmt.query_map([], |r| {
            let role = FileRole::parse(&r.get::<_, String>(2)?).unwrap_or_default();
            Ok((r.get(0)?, r.get(1)?, role, r.get(3)?))
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_over_budget_module_details(&self, pattern: &str) -> Result<Vec<(String, String)>> {
        let mut stmt = self.0.prepare(
            "SELECT p.path, n.details FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id \
             WHERE n.kind = 'module' AND n.details LIKE ?1",
        )?;
        let rows = stmt.query_map([pattern], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_nodes(&self) -> Result<Vec<RawLintNode>> {
        let mut stmt = self.0.prepare(
            "SELECT n.node_hash, n.id, n.kind, n.name, n.qualname, p.path, n.line, n.end_line,
                    n.is_test, n.language, n.generated, n.details
             FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(RawLintNode {
                hash: r.get(0)?,
                id: r.get(1)?,
                kind: r.get(2)?,
                name: r.get(3)?,
                qualname: r.get(4)?,
                path: r.get(5)?,
                line: r.get(6)?,
                end_line: r.get(7)?,
                is_test: r.get::<_, i64>(8)? != 0,
                language: r.get(9)?,
                generated: r.get::<_, i64>(10)? != 0,
                details_raw: r.get(11)?,
            })
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_edges(&self) -> Result<Vec<RawLintEdge>> {
        let mut stmt = self.0.prepare(
            "SELECT e.src_hash, e.dst_hash, e.kind, p.path, e.line, ev.evidence, e.occurrence_count
             FROM edges e
             JOIN path_dictionary p ON p.path_id = e.path_id
             JOIN coverage_evidence ev ON ev.evidence_id = e.confidence_id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ))
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_call_occurrences(&self) -> Result<Vec<RawCallOccurrence>> {
        let mut stmt = self.0.prepare(&format!(
            "SELECT o.src_hash, o.dst_hash, p.path, o.line, o.in_loop
             FROM edge_occurrences o
             JOIN path_dictionary p ON p.path_id = o.owner_id
             WHERE o.kind IN ('{}', '{}')",
            EdgeKind::Calls.as_str(),
            EdgeKind::PossibleCalls.as_str(),
        ))?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get::<_, i64>(4)? != 0,
            ))
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_external_coverage(&self) -> Result<Vec<RawExternalCoverage>> {
        let mut stmt = self.0.prepare(&format!(
            "SELECT p.path, c.line, x.expression, ev.evidence, c.reason_id, c.in_loop
             FROM resolution_coverage c
             JOIN path_dictionary p ON p.path_id = c.path_id
             JOIN coverage_expressions x ON x.expression_id = c.expression_id
             JOIN coverage_evidence ev ON ev.evidence_id = c.evidence_id
             WHERE c.status = '{}'
             ORDER BY p.path, c.line, x.expression",
            CoverageStatus::External.as_str(),
        ))?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get::<_, i64>(5)? != 0,
            ))
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_unresolved_dep_symbols(
        &self,
        status: &str,
        prod_only: bool,
    ) -> Result<Vec<(String, String)>> {
        let sql = if prod_only {
            format!(
                "SELECT p.path, d.symbol FROM {UNRESOLVED_DEPENDENCIES_SQL} d \
                 JOIN path_dictionary p ON p.path_id = d.owner_id \
                 LEFT JOIN files f ON f.path = p.path \
                 WHERE COALESCE(f.is_test, 0) = 0 AND d.resolution = ?1 AND d.symbol != ''"
            )
        } else {
            format!(
                "SELECT p.path, d.symbol FROM {UNRESOLVED_DEPENDENCIES_SQL} d \
                 JOIN path_dictionary p ON p.path_id = d.owner_id \
                 WHERE d.resolution = ?1 ORDER BY p.path, d.symbol"
            )
        };
        let mut stmt = self.0.prepare(&sql)?;
        let rows = stmt.query_map([status], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_local_facts_blobs(&self) -> Result<Vec<(String, Vec<u8>)>> {
        let budget = crate::store::paging::QueryBudget::inherit_or(
            self.0,
            acdd_core::contracts::limits::QueryBudgetClass::Interactive,
        );
        budget.check()?;
        let res = (|| -> Result<Vec<(String, Vec<u8>)>> {
            let mut stmt = self.0.prepare(
                "SELECT lf.path, lf.facts_blob FROM local_facts lf JOIN files f ON f.path = lf.path \
                 WHERE f.status = ?1 AND f.file_role NOT IN (?2, ?3, ?4)",
            )?;
            let rows = stmt.query_map(
                [
                    FileStatus::Indexed.as_str(),
                    FileRole::Documentation.as_str(),
                    FileRole::Archive.as_str(),
                    FileRole::Generated.as_str(),
                ],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
        })();
        res.map_err(|e| budget.classify_err(e))
    }

    fn lint_doc_rule_details(&self, pattern: &str) -> Result<Vec<(String, String)>> {
        let not_archived = not_archived_sql("p.path");
        let mut stmt = self.0.prepare(&format!(
            "SELECT p.path, n.details FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id \
             WHERE n.kind = 'document' AND n.details LIKE ?1 AND {not_archived} ORDER BY p.path, n.line, n.id"
        ))?;
        let rows = stmt.query_map([pattern], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_wire_schema_hashes(&self) -> Result<HashSet<i64>> {
        let mut stmt = self.0.prepare(
            "SELECT node_hash FROM nodes WHERE json_extract(details, '$.attribute_roles.wire_schema') = 1",
        )?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_node_stub_exclusions(&self, lower: &str, upper: &str) -> Result<Vec<RawStubExclusion>> {
        let mut stmt = self.0.prepare(
            "SELECT n.node_hash, p.path, n.kind, n.generated, n.details, f.generated, f.language, f.file_role \
             FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id JOIN files f ON f.path = p.path \
             WHERE p.path >= ?1 AND p.path < ?2",
        )?;
        let rows = stmt.query_map([lower, upper], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get::<_, i64>(3)? != 0,
                r.get(4)?,
                r.get::<_, i64>(5)? != 0,
                r.get(6)?,
                r.get(7)?,
            ))
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_unresolved_references(&self) -> Result<Vec<(String, i64, String)>> {
        let mut stmt = self.0.prepare(&format!(
            "SELECT p.path, c.line, x.expression FROM resolution_coverage c \
             JOIN path_dictionary p ON p.path_id = c.path_id \
             JOIN coverage_expressions x ON x.expression_id = c.expression_id \
             WHERE c.status = '{}'",
            CoverageStatus::Unresolved.as_str()
        ))?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_callable_details(&self) -> Result<Vec<(i64, String)>> {
        let mut stmt = self.0.prepare(
            "SELECT node_hash, details FROM nodes WHERE generated = 0 AND kind IN ('function', 'method')",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_error_handling_rows(&self) -> Result<Vec<RawErrorHandling>> {
        let mut stmt = self.0.prepare(
            "SELECT n.node_hash, p.path, n.qualname, n.language, json_extract(n.details, '$.error_handling_facts') \
             FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id \
             WHERE json_extract(n.details, '$.error_handling_facts') IS NOT NULL",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_line_callees(&self, src_hashes: &[i64]) -> Result<Vec<(i64, i64, i64, String)>> {
        if src_hashes.is_empty() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        Self::for_each_id_chunk(src_hashes, |chunk, placeholders| {
            let sql = format!(
                "SELECT o.src_hash, o.line, dst.node_hash, dst.name \
                 FROM edge_occurrences o \
                 JOIN nodes src ON src.node_hash = o.src_hash AND o.owner_id = src.path_id \
                 JOIN nodes dst ON dst.node_hash = o.dst_hash \
                 WHERE o.kind = '{}' AND o.src_hash IN ({placeholders})",
                EdgeKind::Calls.as_str(),
            );
            let mut stmt = self.0.prepare(&sql)?;
            let mut rows = stmt.query(rusqlite::params_from_iter(chunk.iter()))?;
            while let Some(r) = rows.next()? {
                out.push((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?));
            }
            Ok(())
        })?;
        Ok(out)
    }

    fn lint_test_facts_by_ids(&self, ids_json: &str) -> Result<Vec<(String, Option<String>)>> {
        let mut stmt = self.0.prepare(
            "SELECT n.id, json_extract(n.details, '$.test_facts') FROM nodes n \
             WHERE n.id IN (SELECT value FROM json_each(?1))",
        )?;
        let rows = stmt.query_map([ids_json], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_unresolved_symbol_hashes(&self, loaders: &[&str]) -> Result<HashSet<i64>> {
        let loader_clause = if loaders.is_empty() {
            String::new()
        } else {
            let joined = loaders
                .iter()
                .map(|s| format!("'{s}'"))
                .collect::<Vec<_>>()
                .join(", ");
            format!(" OR x.expression IN ({joined})")
        };
        let mut stmt = self.0.prepare(&format!(
            "SELECT DISTINCT n.node_hash FROM resolution_coverage c \
             JOIN nodes n ON n.path_id = c.path_id \
             LEFT JOIN coverage_expressions x ON x.expression_id = c.expression_id \
             WHERE ((c.status IN ('{}', '{}') AND c.reason_id NOT IN ({}, {}, {})){loader_clause}) \
               AND c.line BETWEEN n.line AND MAX(n.line, n.end_line)",
            CoverageStatus::Unresolved.as_str(),
            CoverageStatus::Ambiguous.as_str(),
            UnresolvedReason::MissingIndexedImport.id(),
            UnresolvedReason::AliasTargetMissing.id(),
            UnresolvedReason::TypeOnlyImport.id(),
        ))?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_stub_param_rows(&self) -> Result<Vec<RawStubParam>> {
        let mut stmt = self.0.prepare(
            "SELECT n.node_hash, p.path, n.qualname, n.line, json_extract(n.details, '$.stub_kind'), \
                    json_extract(n.details, '$.param_reads') \
             FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id \
             WHERE json_extract(n.details, '$.stub_kind') IS NOT NULL \
                OR json_extract(n.details, '$.param_reads') IS NOT NULL",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_module_export_details(&self) -> Result<Vec<(i64, String)>> {
        let mut stmt = self.0.prepare(
            "SELECT node_hash, details FROM nodes WHERE kind = 'module' AND is_test = 0 AND details LIKE '%\"exports\"%'",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_build_script_paths(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .0
            .prepare("SELECT path FROM files WHERE path = 'build.rs' OR path LIKE '%/build.rs'")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_import_edge_pairs(&self) -> Result<Vec<(i64, i64)>> {
        let mut stmt = self.0.prepare(&format!(
            "SELECT src_hash, dst_hash FROM edges WHERE kind = '{}'",
            EdgeKind::Imports.as_str()
        ))?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_edge_evidence_rows(&self) -> Result<Vec<(i64, String, i64, String)>> {
        let mut stmt = self.0.prepare(&format!(
            "SELECT o.src_hash, o.kind, o.dst_hash, ev.evidence FROM edge_occurrences o \
             JOIN coverage_evidence ev ON ev.evidence_id = o.evidence_id \
             WHERE o.kind IN ('{}', '{}', '{}', '{}', '{}')",
            EdgeKind::Calls.as_str(),
            EdgeKind::References.as_str(),
            EdgeKind::PossibleCalls.as_str(),
            EdgeKind::Implements.as_str(),
            EdgeKind::Imports.as_str(),
        ))?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_prod_node_details(&self) -> Result<Vec<(i64, String)>> {
        let mut stmt = self.0.prepare(
            "SELECT node_hash, details FROM nodes WHERE is_test = 0 AND details != '{}'",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_namesake_rows(&self, names_json: &str) -> Result<Vec<(String, String, bool, String)>> {
        let mut stmt = self.0.prepare(
            "SELECT p.path, n.qualname, n.is_test OR n.generated, n.kind FROM nodes n \
             JOIN path_dictionary p ON p.path_id = n.path_id \
             WHERE n.name IN (SELECT value FROM json_each(?1))",
        )?;
        let rows = stmt.query_map([names_json], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_syntax_errors(
        &self,
        prefix: &str,
        lower: &str,
        upper: &str,
        profiles_json: &str,
    ) -> Result<Vec<RawSyntaxError>> {
        let mut stmt = self.0.prepare(
            "SELECT e.path, e.line, e.end_line, COALESCE(f.language, ''), e.message FROM errors e JOIN files f ON f.path = e.path \
             WHERE (?1 = '' OR e.path = ?1 OR (e.path >= ?2 AND e.path < ?3)) \
               AND f.language IN (SELECT value FROM json_each(?4)) \
             ORDER BY e.path, e.line, e.end_line, e.message, e.rowid",
        )?;
        let rows = stmt.query_map(
            rusqlite::params![prefix, lower, upper, profiles_json],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_analysis_gap_spans(&self, best_effort_json: &str) -> Result<Vec<RawAnalysisGapSpan>> {
        let mut out = Vec::new();
        {
            let mut stmt = self.0.prepare(
                "SELECT e.path, e.line, e.end_line FROM errors e JOIN files f ON f.path = e.path \
                 WHERE f.language IN (SELECT value FROM json_each(?1))",
            )?;
            for row in stmt.query_map([best_effort_json], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    crate::models::sql_usize(r.get::<_, i64>(1)?, 1),
                    crate::models::sql_usize(r.get::<_, i64>(2)?, 1),
                ))
            })? {
                let (path, line, end_line) = row?;
                out.push((path, line, end_line.max(line), true));
            }
        }
        {
            let mut stmt = self.0.prepare(
                "SELECT p.path, c.line FROM resolution_coverage c \
                 JOIN coverage_expressions x ON x.expression_id = c.expression_id \
                 JOIN path_dictionary p ON p.path_id = c.path_id \
                 WHERE x.expression = ?1",
            )?;
            for row in stmt.query_map(
                [acdd_core::contracts::facts::MACRO_EXPANSION_NOT_ANALYZED_MARKER],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        crate::models::sql_usize(r.get::<_, i64>(1)?, 1),
                    ))
                },
            )? {
                let (path, line) = row?;
                out.push((path, line, line, false));
            }
        }
        Ok(out)
    }

    fn lint_type_homonym_rows(&self) -> Result<Vec<RawHomonym>> {
        let sql = format!(
            "SELECT n.name, n.qualname, p.path, n.line, n.language, \
                    (SELECT o.name FROM edges c JOIN nodes o ON o.node_hash = c.src_hash \
                     WHERE c.kind = '{contains}' AND c.dst_hash = n.node_hash AND o.kind IN ('{class}','{strukt}','{enm}','{trt}','{iface}') LIMIT 1), \
                    json_extract(n.details, '$.{is_public}'), \
                    (WITH RECURSIVE anc(h, depth) AS ( \
                        SELECT c.src_hash, 1 FROM edges c WHERE c.kind = '{contains}' AND c.dst_hash = n.node_hash \
                        UNION SELECT c.src_hash, anc.depth + 1 FROM edges c JOIN anc ON c.dst_hash = anc.h WHERE c.kind = '{contains}') \
                     SELECT json_extract(owner.details, '$.{is_public}') FROM anc \
                     JOIN nodes owner ON owner.node_hash = anc.h \
                     WHERE owner.kind IN ('{class}','{strukt}','{enm}','{trt}','{iface}') \
                     ORDER BY anc.depth DESC LIMIT 1), \
                    n.node_hash \
             FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id \
             WHERE n.is_test = 0 AND n.generated = 0 AND n.kind IN ('{class}','{strukt}','{enm}','{trt}','{iface}') \
               AND NOT EXISTS (WITH RECURSIVE anc(h) AS ( \
                   SELECT c.src_hash FROM edges c WHERE c.kind = '{contains}' AND c.dst_hash = n.node_hash \
                   UNION SELECT c.src_hash FROM edges c JOIN anc ON c.dst_hash = anc.h WHERE c.kind = '{contains}') \
                   SELECT 1 FROM anc JOIN nodes owner ON owner.node_hash = anc.h WHERE owner.kind IN ('{func}','{method}')) \
             ORDER BY p.path, n.line, n.id",
            contains = EdgeKind::Contains.as_str(),
            func = NodeKind::Function.as_str(),
            method = NodeKind::Method.as_str(),
            class = NodeKind::Class.as_str(),
            strukt = NodeKind::Struct.as_str(),
            enm = NodeKind::Enum.as_str(),
            trt = NodeKind::Trait.as_str(),
            iface = NodeKind::Interface.as_str(),
            is_public = NodeDetailKey::IS_PUBLIC,
        );
        let mut stmt = self.0.prepare(&sql)?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
            ))
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_scoped_nodes(
        &self,
        prefix: &str,
        lower: &str,
        upper: &str,
        filter: ScopedLintNodeFilter<'_>,
    ) -> Result<Vec<RawScopedLintNode>> {
        let (predicate, bound_str, bound_num): (&str, Option<&str>, Option<i64>) = match filter {
            ScopedLintNodeFilter::ProdWithDetail(pat) => (
                "n.is_test = 0 AND n.kind NOT IN ('module', 'file') AND n.details LIKE ?4",
                Some(pat),
                None,
            ),
            ScopedLintNodeFilter::ModuleWithDetail(pat) => (
                "n.is_test = 0 AND n.kind = 'module' AND n.details LIKE ?4",
                Some(pat),
                None,
            ),
            ScopedLintNodeFilter::TestSpanOver(max_fn) => (
                "n.is_test = 1 AND n.kind IN ('function', 'method') AND n.end_line - n.line + 1 > ?4",
                None,
                Some(i64::try_from(max_fn)?),
            ),
        };
        let mut stmt = self.0.prepare(&format!(
            "SELECT n.qualname, p.path, n.line, n.end_line, n.details FROM nodes n \
             JOIN path_dictionary p ON p.path_id = n.path_id \
             WHERE n.generated = 0 AND {predicate} AND (?1 = '' OR p.path = ?1 OR (p.path >= ?2 AND p.path < ?3)) \
             ORDER BY p.path, n.line, n.id"
        ))?;
        let map_row =
            |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?));
        let rows = if let Some(s) = bound_str {
            stmt.query_map(rusqlite::params![prefix, lower, upper, s], map_row)?
                .collect::<rusqlite::Result<_>>()?
        } else {
            stmt.query_map(
                rusqlite::params![prefix, lower, upper, bound_num.unwrap_or(0)],
                map_row,
            )?
            .collect::<rusqlite::Result<_>>()?
        };
        Ok(rows)
    }

    fn lint_broken_doc_links(&self, doc_path: &str) -> Result<Vec<(String, i64, Option<String>)>> {
        let not_archived_p = not_archived_sql("p.path");
        let mut stmt = self.0.prepare(&format!(
            "SELECT p.path, CAST(json_extract(c.value,'$.line') AS INTEGER) AS line, json_extract(c.value,'$.target') AS target \
             FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id JOIN json_each(n.details,'$.citations') c \
             WHERE n.kind = '{}' AND p.path = ?1 AND {not_archived_p} \
               AND NOT EXISTS (SELECT 1 FROM edges e JOIN coverage_evidence v ON v.evidence_id = e.evidence_id \
                 WHERE e.kind = '{}' AND e.src_hash = n.node_hash AND e.line = CAST(json_extract(c.value,'$.line') AS INTEGER) \
                   AND v.evidence = json_extract(c.value,'$.target')) \
             ORDER BY p.path, line, target",
            NodeKind::Document.as_str(),
            EdgeKind::CitesDoc.as_str(),
        ))?;
        let rows = stmt.query_map([doc_path], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_doc_metadata_nodes(&self, doc_path: &str) -> Result<Vec<(String, i64, String)>> {
        let not_archived_p = not_archived_sql("p.path");
        let mut stmt = self.0.prepare(&format!(
            "SELECT p.path, n.line, n.details FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id \
             WHERE n.kind = '{}' AND (?1 = '' OR p.path = ?1) AND {not_archived_p} ORDER BY p.path, n.line, n.id",
            NodeKind::Document.as_str(),
        ))?;
        let rows = stmt.query_map([doc_path], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_stored_doc_errors(&self) -> Result<Vec<(String, i64, String, String)>> {
        let mut stmt = self.0.prepare(&format!(
            "SELECT e.path, e.line, f.language, e.message FROM errors e JOIN files f ON f.path = e.path \
             WHERE f.file_role = '{}' ORDER BY e.path, e.line, e.message",
            FileRole::Documentation,
        ))?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_indexed_code_paths(&self, paths_json: &str) -> Result<HashSet<String>> {
        let mut stmt = self.0.prepare(
            "SELECT path FROM files WHERE status = 'indexed' AND path IN (SELECT value FROM json_each(?1)) AND COALESCE(language, '') != 'markdown'",
        )?;
        let rows = stmt.query_map([paths_json], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_doc_claim_targets(&self, paths_json: &str) -> Result<Vec<RawDocClaimTarget>> {
        let mut stmt = self.0.prepare(&format!(
            "SELECT p.path, n.id, n.name, n.qualname, n.line, n.end_line FROM nodes n \
             JOIN path_dictionary p ON p.path_id = n.path_id \
             WHERE p.path IN (SELECT value FROM json_each(?1)) \
               AND n.kind NOT IN ('{}','{}','{}','file','impl') \
             ORDER BY p.path, n.line, n.id",
            NodeKind::Document.as_str(),
            NodeKind::Invariant.as_str(),
            NodeKind::Module.as_str(),
        ))?;
        let rows = stmt.query_map([paths_json], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_governed_invariant_edges(&self) -> Result<Vec<(i64, i64)>> {
        let mut stmt = self.0.prepare(&format!(
            "SELECT e.src_hash, e.dst_hash FROM edges e JOIN nodes n ON n.node_hash = e.src_hash \
             WHERE e.kind = '{}' AND n.kind = '{}'",
            EdgeKind::Governs.as_str(),
            NodeKind::Invariant.as_str(),
        ))?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_indexed_file_count(&self, prefix: &str, lower: &str, upper: &str) -> Result<usize> {
        crate::store::paging::count(
            self.0,
            "SELECT count(*) FROM files f WHERE f.status='indexed' AND (?1='' OR f.path=?1 OR (f.path>=?2 AND f.path<?3))",
            &[&prefix, &lower, &upper],
        )
    }

    fn lint_supported_source_count(
        &self,
        prefix: &str,
        lower: &str,
        upper: &str,
        profiles_json: &str,
    ) -> Result<usize> {
        crate::store::paging::count(
            self.0,
            "SELECT count(*) FROM files f WHERE f.status='indexed' AND (?1='' OR f.path=?1 OR (f.path>=?2 AND f.path<?3)) AND f.language IN (SELECT value FROM json_each(?4))",
            &[&prefix, &lower, &upper, &profiles_json],
        )
    }

    fn lint_supported_language_counts(
        &self,
        prefix: &str,
        lower: &str,
        upper: &str,
        profiles_json: &str,
        limit: usize,
    ) -> Result<Vec<(String, usize)>> {
        let mut stmt = self.0.prepare(
            "SELECT f.language, count(*) FROM files f WHERE f.status='indexed' AND (?1='' OR f.path=?1 OR (f.path>=?2 AND f.path<?3)) AND f.language IN (SELECT value FROM json_each(?4)) GROUP BY f.language ORDER BY f.language LIMIT ?5",
        )?;
        let rows = stmt.query_map(
            rusqlite::params![prefix, lower, upper, profiles_json, i64::try_from(limit)?],
            |r| Ok((r.get(0)?, crate::models::sql_usize(r.get::<_, i64>(1)?, 0))),
        )?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    fn lint_syntax_diagnostics_page(
        &self,
        prefix: &str,
        lower: &str,
        upper: &str,
        profiles_json: &str,
        options: &acdd_core::response::QueryOptions,
    ) -> Result<serde_json::Value> {
        let (msg_expr, trunc_expr) = if options.detail == acdd_core::response::Detail::Full {
            ("e.message", "0")
        } else {
            ("substr(e.message,1,512)", "length(e.message)>512")
        };
        let best_effort_json =
            crate::languages::profile::language_profile::GrammarFidelity::best_effort_json()?;
        let sql = format!(
            "SELECT CASE WHEN f.language IN (SELECT value FROM json_each(?5)) THEN 'syntax.parse_gap' ELSE 'syntax.parse' END rule_id,\
                    CASE WHEN f.language IN (SELECT value FROM json_each(?5)) THEN 'warn' ELSE 'error' END severity,\
                    f.language,e.path,e.line,e.end_line,{msg_expr} message,{trunc_expr} message_truncated \
             FROM errors e JOIN files f ON f.path=e.path \
             WHERE (?1='' OR f.path=?1 OR (f.path>=?2 AND f.path<?3)) \
               AND f.language IN (SELECT value FROM json_each(?4)) \
             ORDER BY e.path,e.line,e.end_line,e.message,e.rowid"
        );
        crate::store::paging::query(
            self.0,
            &sql,
            &[&prefix, &lower, &upper, &profiles_json, &best_effort_json],
            options,
        )
    }

    fn prod_max_end_by_path(
        &self,
        prefixes: &[&str],
    ) -> Result<std::collections::BTreeMap<String, usize>> {
        crate::store::test_scope::prod_max_end_by_path(self.0, prefixes)
    }

    fn lint_db_path(&self) -> Option<std::path::PathBuf> {
        self.0
            .path()
            .filter(|p| !p.is_empty())
            .map(std::path::PathBuf::from)
    }

    fn active_budget_snapshot(&self) -> Option<crate::store::paging::ActiveBudget> {
        crate::store::paging::QueryBudget::active_snapshot(self.0)
    }

    fn with_budget_duration(
        &self,
        duration: std::time::Duration,
        f: &mut super::super::view::BudgetScope<'_>,
    ) -> Result<()> {
        let budget = crate::store::paging::QueryBudget::with_duration(self.0, duration);
        let check = || budget.check();
        f(&check).map_err(|e| budget.classify_err(e))
    }

    fn with_budget_class(
        &self,
        class: acdd_core::contracts::limits::QueryBudgetClass,
        f: &mut super::super::view::BudgetScope<'_>,
    ) -> Result<()> {
        let budget = crate::store::paging::QueryBudget::for_class(self.0, class);
        let check = || budget.check();
        f(&check).map_err(|e| budget.classify_err(e))
    }

    fn with_budget_snapshot(
        &self,
        snap: Option<crate::store::paging::ActiveBudget>,
        fallback: acdd_core::contracts::limits::QueryBudgetClass,
        f: &mut super::super::view::BudgetScope<'_>,
    ) -> Result<()> {
        let budget = match snap {
            Some(s) => crate::store::paging::QueryBudget::attach_inherited(self.0, s),
            None => crate::store::paging::QueryBudget::inherit_or(self.0, fallback),
        };
        let check = || budget.check();
        f(&check).map_err(|e| budget.classify_err(e))
    }

    fn live_link_neighbors(
        &self,
        keys_json: &str,
        live_json: &str,
    ) -> Result<Vec<crate::models::Node>> {
        let mut stmt = self.0.prepare(
            "SELECT p.path, f.language, n.id, n.kind, n.name, n.qualname, n.line, n.end_line, n.is_test, n.details \
             FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id JOIN files f ON f.path = p.path \
             WHERE p.path NOT IN (SELECT value FROM json_each(?2)) AND (\
               n.kind IN ('module', 'module_declaration') OR n.name IN (SELECT value FROM json_each(?1)) \
               OR n.qualname IN (SELECT value FROM json_each(?1)) \
               OR EXISTS (SELECT 1 FROM shared_owners so WHERE so.owner_id = n.path_id AND so.kind_id = 2))",
        )?;
        let rows = stmt.query_map([keys_json, live_json], |row| {
            let (Some(kind), Some(language)) = (
                NodeKind::parse(&row.get::<_, String>(3)?),
                row.get::<_, Option<String>>(1)?
                    .as_deref()
                    .and_then(crate::models::tags::LanguageId::parse),
            ) else {
                return Ok(None);
            };
            let details = row
                .get::<_, Option<String>>(9)?
                .filter(|r| !r.is_empty())
                .map_or(serde_json::Value::Null, |r| {
                    serde_json::from_str(&r).unwrap_or(serde_json::Value::Null)
                });
            let (line, end_line): (i64, i64) = (row.get(6)?, row.get(7)?);
            Ok(Some(crate::models::Node {
                id: row.get(2)?,
                kind,
                name: row.get(4)?,
                qualname: row.get(5)?,
                path: row.get(0)?,
                language,
                line: crate::models::sql_usize(line, 1),
                end_line: crate::models::sql_usize(end_line.max(line), 1),
                is_test: row.get::<_, i64>(8)? != 0,
                generated: false,
                details,
                native_semantic: None,
            }))
        })?;
        rows.filter_map(Result::transpose)
            .collect::<rusqlite::Result<_>>()
            .map_err(Into::into)
    }
}

macro_rules! fwd_lint_lattice {
    ($(fn $name:ident(&self $(, $arg:ident : $ty:ty)*) -> $ret:ty;)*) => {
        impl LintLattice for Connection {
            $(fn $name(&self $(, $arg: $ty)*) -> $ret { SqliteLattice(self).$name($($arg),*) })*
        }
        impl LintLattice for OwnedSqliteLattice {
            $(fn $name(&self $(, $arg: $ty)*) -> $ret { SqliteLattice(&self.0).$name($($arg),*) })*
        }
        impl LintLattice for crate::store::reader::open::LockedConnection {
            $(fn $name(&self $(, $arg: $ty)*) -> $ret { SqliteLattice(self).$name($($arg),*) })*
        }
    };
}

fwd_lint_lattice! {
    fn lint_indexed_files(&self) -> Result<Vec<RawLintFile>>;
    fn lint_over_budget_module_details(&self, pattern: &str) -> Result<Vec<(String, String)>>;
    fn lint_nodes(&self) -> Result<Vec<RawLintNode>>;
    fn lint_edges(&self) -> Result<Vec<RawLintEdge>>;
    fn lint_call_occurrences(&self) -> Result<Vec<RawCallOccurrence>>;
    fn lint_external_coverage(&self) -> Result<Vec<RawExternalCoverage>>;
    fn lint_unresolved_dep_symbols(&self, status: &str, prod_only: bool) -> Result<Vec<(String, String)>>;
    fn lint_local_facts_blobs(&self) -> Result<Vec<(String, Vec<u8>)>>;
    fn lint_doc_rule_details(&self, pattern: &str) -> Result<Vec<(String, String)>>;
    fn lint_wire_schema_hashes(&self) -> Result<HashSet<i64>>;
    fn lint_node_stub_exclusions(&self, lower: &str, upper: &str) -> Result<Vec<RawStubExclusion>>;
    fn lint_unresolved_references(&self) -> Result<Vec<(String, i64, String)>>;
    fn lint_callable_details(&self) -> Result<Vec<(i64, String)>>;
    fn lint_error_handling_rows(&self) -> Result<Vec<RawErrorHandling>>;
    fn lint_line_callees(&self, src_hashes: &[i64]) -> Result<Vec<(i64, i64, i64, String)>>;
    fn lint_test_facts_by_ids(&self, ids_json: &str) -> Result<Vec<(String, Option<String>)>>;
    fn lint_unresolved_symbol_hashes(&self, loaders: &[&str]) -> Result<HashSet<i64>>;
    fn lint_stub_param_rows(&self) -> Result<Vec<RawStubParam>>;
    fn lint_module_export_details(&self) -> Result<Vec<(i64, String)>>;
    fn lint_build_script_paths(&self) -> Result<Vec<String>>;
    fn lint_import_edge_pairs(&self) -> Result<Vec<(i64, i64)>>;
    fn lint_edge_evidence_rows(&self) -> Result<Vec<(i64, String, i64, String)>>;
    fn lint_prod_node_details(&self) -> Result<Vec<(i64, String)>>;
    fn lint_namesake_rows(&self, names_json: &str) -> Result<Vec<(String, String, bool, String)>>;
    fn lint_syntax_errors(&self, prefix: &str, lower: &str, upper: &str, profiles_json: &str) -> Result<Vec<RawSyntaxError>>;
    fn lint_analysis_gap_spans(&self, best_effort_json: &str) -> Result<Vec<RawAnalysisGapSpan>>;
    fn lint_type_homonym_rows(&self) -> Result<Vec<RawHomonym>>;
    fn lint_scoped_nodes(&self, prefix: &str, lower: &str, upper: &str, filter: ScopedLintNodeFilter<'_>) -> Result<Vec<RawScopedLintNode>>;
    fn lint_broken_doc_links(&self, doc_path: &str) -> Result<Vec<(String, i64, Option<String>)>>;
    fn lint_doc_metadata_nodes(&self, doc_path: &str) -> Result<Vec<(String, i64, String)>>;
    fn lint_stored_doc_errors(&self) -> Result<Vec<(String, i64, String, String)>>;
    fn lint_indexed_code_paths(&self, paths_json: &str) -> Result<HashSet<String>>;
    fn lint_doc_claim_targets(&self, paths_json: &str) -> Result<Vec<RawDocClaimTarget>>;
    fn lint_governed_invariant_edges(&self) -> Result<Vec<(i64, i64)>>;
    fn lint_indexed_file_count(&self, prefix: &str, lower: &str, upper: &str) -> Result<usize>;
    fn lint_supported_source_count(&self, prefix: &str, lower: &str, upper: &str, profiles_json: &str) -> Result<usize>;
    fn lint_supported_language_counts(&self, prefix: &str, lower: &str, upper: &str, profiles_json: &str, limit: usize) -> Result<Vec<(String, usize)>>;
    fn lint_syntax_diagnostics_page(&self, prefix: &str, lower: &str, upper: &str, profiles_json: &str, options: &acdd_core::response::QueryOptions) -> Result<serde_json::Value>;
    fn prod_max_end_by_path(&self, prefixes: &[&str]) -> Result<std::collections::BTreeMap<String, usize>>;
    fn lint_db_path(&self) -> Option<std::path::PathBuf>;
    fn active_budget_snapshot(&self) -> Option<crate::store::paging::ActiveBudget>;
    fn with_budget_duration(&self, duration: std::time::Duration, f: &mut super::super::view::BudgetScope<'_>) -> Result<()>;
    fn with_budget_class(&self, class: acdd_core::contracts::limits::QueryBudgetClass, f: &mut super::super::view::BudgetScope<'_>) -> Result<()>;
    fn with_budget_snapshot(&self, snap: Option<crate::store::paging::ActiveBudget>, fallback: acdd_core::contracts::limits::QueryBudgetClass, f: &mut super::super::view::BudgetScope<'_>) -> Result<()>;
    fn live_link_neighbors(&self, keys_json: &str, live_json: &str) -> Result<Vec<crate::models::Node>>;
}
