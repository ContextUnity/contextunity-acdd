//! SQLite-backed [`AnalyzeLattice`] implementation serving `spectrum/analyze/`.

use super::super::view::{
    is_non_prod_raw, path_in_scope, AnalyzeLattice, BudgetCheck, PageRankGraph, RawAnalyzeNode,
    RawBoundaryEdge, RawGraphEdge, RawOverlaySymbol,
};
use super::types::{OwnedSqliteLattice, SqliteLattice};
use crate::models::details::NodeDetailKey;
use crate::models::tags::CoverageStatus;
use crate::store::reader::{selectors::path_bounds, sql::UNRESOLVED_DEPENDENCIES_SQL};
use crate::store::schema::not_archived_sql;
use acdd_core::response::{CoverageOptions, QueryOptions};
use anyhow::{ensure, Result};
use rusqlite::{Connection, OptionalExtension, Row, ToSql};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};

const NON_DEP_EDGES: &str =
    "'contains','documents','governs','cites_doc','cited_by_doc','references_doc','governed_by'";
const NODE_COLS: &str =
    "n.node_hash,n.id,n.kind,n.name,n.qualname,p.path,n.line,n.end_line,n.language,n.details,\
     json_extract(n.details,'$.entrypoint'),json_extract(n.details,'$.cognitive_complexity'),n.is_test,\
     n.generated OR EXISTS(SELECT 1 FROM files af WHERE af.path=p.path AND af.file_role='archive')";

fn map_node_row(r: &Row<'_>) -> rusqlite::Result<RawAnalyzeNode> {
    Ok(RawAnalyzeNode {
        hash: r.get(0)?,
        id: r.get(1)?,
        kind: r.get(2)?,
        name: r.get(3)?,
        qualname: r.get(4)?,
        path: r.get(5)?,
        line: r.get(6)?,
        end_line: r.get(7)?,
        language: r.get(8)?,
        details_raw: r.get(9)?,
        entrypoint: r.get(10)?,
        cognitive_complexity: r.get(11)?,
        is_test: r.get::<_, i64>(12)? != 0,
        non_prod_file: r.get::<_, i64>(13)? != 0,
    })
}

fn collect_rows<T>(
    conn: &Connection,
    sql: &str,
    params: &[&dyn ToSql],
    budget: Option<&BudgetCheck<'_>>,
    map: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    let mut stmt = conn.prepare(sql)?;
    let mut out = Vec::new();
    for row in stmt.query_map(params, map)? {
        budget.map_or(Ok(()), |c| c())?;
        out.push(row?);
    }
    Ok(out)
}

fn load_nodes(
    conn: &Connection,
    sql: &str,
    params: &[&dyn ToSql],
    max_nodes: Option<usize>,
    prod_only: bool,
    budget: &BudgetCheck<'_>,
) -> Result<Vec<RawAnalyzeNode>> {
    let mut stmt = conn.prepare(sql)?;
    let mut out = Vec::new();
    for row in stmt.query_map(params, map_node_row)? {
        budget()?;
        let node = row?;
        if prod_only && (node.is_test || node.non_prod_file || is_non_prod_raw(&node.details_raw)) {
            continue;
        }
        out.push(node);
        ensure!(
            max_nodes.is_none_or(|l| out.len() <= l),
            "PageRank graph exceeds {} node budget",
            max_nodes.unwrap_or_default()
        );
    }
    budget()?;
    Ok(out)
}

impl AnalyzeLattice for SqliteLattice<'_> {
    fn analyze_nodes_in_scope(
        &self,
        scope: &str,
        max_nodes: Option<usize>,
        prod_only: bool,
        budget: &BudgetCheck<'_>,
    ) -> Result<Vec<RawAnalyzeNode>> {
        let (prefix, end) = path_bounds(scope);
        let sql = format!(
            "SELECT {NODE_COLS} FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id \
             WHERE (?1='' OR p.path=?1 OR (p.path>=?2 AND p.path<?3)) \
               AND n.is_test=0 AND n.generated=0 AND n.kind NOT IN('document','invariant')"
        );
        load_nodes(
            self.0,
            &sql,
            &[&scope, &prefix, &end],
            max_nodes,
            prod_only,
            budget,
        )
    }

    fn analyze_nodes_by_hashes(
        &self,
        hashes: &[i64],
        budget: &BudgetCheck<'_>,
    ) -> Result<BTreeMap<i64, RawAnalyzeNode>> {
        let mut out = BTreeMap::new();
        Self::for_each_id_chunk(hashes, |chunk, placeholders| {
            let sql = format!(
                "SELECT {NODE_COLS} FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id \
                 WHERE n.node_hash IN ({placeholders})"
            );
            let params: Vec<&dyn ToSql> = chunk.iter().map(|id| id as &dyn ToSql).collect();
            for n in load_nodes(self.0, &sql, &params, None, false, budget)? {
                out.insert(n.hash, n);
            }
            Ok(())
        })?;
        Ok(out)
    }

    fn analyze_boundary_edges(
        &self,
        scope: &str,
        budget: &BudgetCheck<'_>,
    ) -> Result<Vec<RawBoundaryEdge>> {
        let (prefix, end) = path_bounds(scope);
        let sql = format!(
            "SELECT e.src_hash,src_n.id,src_p.path,src_n.line,src_n.details,e.dst_hash,dst_n.id,dst_p.path,dst_n.details,e.kind \
             FROM edges e JOIN nodes src_n ON src_n.node_hash=e.src_hash JOIN path_dictionary src_p ON src_p.path_id=src_n.path_id \
             JOIN nodes dst_n ON dst_n.node_hash=e.dst_hash JOIN path_dictionary dst_p ON dst_p.path_id=dst_n.path_id \
             WHERE e.kind NOT IN({NON_DEP_EDGES}) AND src_n.is_test=0 AND src_n.generated=0 AND dst_n.is_test=0 AND dst_n.generated=0 \
               AND (?1='' OR src_p.path=?1 OR (src_p.path>=?2 AND src_p.path<?3) OR dst_p.path=?1 OR (dst_p.path>=?2 AND dst_p.path<?3))"
        );
        collect_rows(self.0, &sql, &[&scope, &prefix, &end], Some(budget), |r| {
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
                r.get(9)?,
            ))
        })
    }

    fn analyze_boundary_deps(
        &self,
        scope: &str,
        budget: &BudgetCheck<'_>,
    ) -> Result<Vec<(String, String, String)>> {
        let (prefix, end) = path_bounds(scope);
        let sql = format!(
            "SELECT d.symbol,d.kind,d.resolution FROM {UNRESOLVED_DEPENDENCIES_SQL} d JOIN path_dictionary p ON p.path_id=d.owner_id \
             WHERE (?1='' OR p.path=?1 OR (p.path>=?2 AND p.path<?3)) AND d.resolution IN('{}','{}','{}')",
            CoverageStatus::External.as_str(),
            CoverageStatus::Unresolved.as_str(),
            CoverageStatus::Ambiguous.as_str(),
        );
        collect_rows(self.0, &sql, &[&scope, &prefix, &end], Some(budget), |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
    }

    fn analyze_static_file_pairs(
        &self,
        paths: &BTreeSet<String>,
        budget: &BudgetCheck<'_>,
    ) -> Result<HashSet<(String, String)>> {
        if paths.is_empty() {
            return Ok(HashSet::new());
        }
        budget()?;
        let paths_json = serde_json::to_string(&paths.iter().collect::<Vec<_>>())?;
        let sql = format!(
            "SELECT DISTINCT sp.path, dp.path FROM edges e JOIN nodes s ON s.node_hash=e.src_hash \
             JOIN path_dictionary sp ON sp.path_id=s.path_id JOIN nodes d ON d.node_hash=e.dst_hash \
             JOIN path_dictionary dp ON dp.path_id=d.path_id \
             WHERE e.kind NOT IN ({NON_DEP_EDGES}) AND sp.path!=dp.path \
               AND sp.path IN (SELECT value FROM json_each(?1)) AND dp.path IN (SELECT value FROM json_each(?1))"
        );
        Ok(collect_rows(self.0, &sql, &[&paths_json], None, |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .into_iter()
        .map(|(a, b)| if a < b { (a, b) } else { (b, a) })
        .collect())
    }

    fn analyze_shared_callee_siblings(
        &self,
        changed_paths: &[String],
    ) -> Result<Vec<(String, String, usize)>> {
        let changed_json = serde_json::to_string(changed_paths)?;
        let sql = "SELECT p_chg.path, p_sib.path, COUNT(DISTINCT e1.dst_hash) AS shared_callees \
             FROM json_each(?1) chg JOIN path_dictionary p_chg ON p_chg.path = chg.value \
             JOIN nodes n_chg ON n_chg.path_id = p_chg.path_id \
             JOIN edges e1 ON e1.src_hash = n_chg.node_hash AND e1.kind = 'calls' \
             JOIN edges e2 ON e2.dst_hash = e1.dst_hash AND e2.kind = 'calls' \
             JOIN nodes n_sib ON n_sib.node_hash = e2.src_hash \
             JOIN path_dictionary p_sib ON p_sib.path_id = n_sib.path_id \
             WHERE p_sib.path NOT IN (SELECT value FROM json_each(?1)) \
             GROUP BY p_chg.path, p_sib.path ORDER BY shared_callees DESC, p_sib.path ASC";
        collect_rows(self.0, sql, &[&changed_json], None, |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
    }

    fn analyze_called_targets(
        &self,
        calls_kind: &str,
        budget: &BudgetCheck<'_>,
    ) -> Result<HashSet<i64>> {
        let mut stmt = self.0.prepare(
            "SELECT DISTINCT e.dst_hash, s.details FROM edges e JOIN nodes s ON s.node_hash=e.src_hash WHERE e.kind=?1 AND e.src_hash!=e.dst_hash AND s.is_test=0 AND s.generated=0",
        )?;
        let mut called = HashSet::new();
        for row in stmt.query_map([calls_kind], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })? {
            budget()?;
            let (dst, sd) = row?;
            if !is_non_prod_raw(&sd) {
                called.insert(dst);
            }
        }
        Ok(called)
    }

    fn analyze_entrypoint_candidates(
        &self,
        budget: &BudgetCheck<'_>,
    ) -> Result<Vec<RawAnalyzeNode>> {
        let sql = format!(
            "SELECT {NODE_COLS} FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id \
             WHERE n.is_test=0 AND n.generated=0 AND (\
               (json_extract(n.details,'$.{ep}') IS NOT NULL AND json_extract(n.details,'$.{ep}')<>'test') \
               OR json_extract(n.details,'$.{pk}')=1)",
            ep = NodeDetailKey::ENTRYPOINT,
            pk = NodeDetailKey::IS_PUBLIC,
        );
        load_nodes(self.0, &sql, &[], None, true, budget)
    }

    fn analyze_frontier_edges(
        &self,
        frontier: &[i64],
        inbound: bool,
        prod_only: bool,
        budget: &BudgetCheck<'_>,
    ) -> Result<Vec<RawGraphEdge>> {
        const MAX_FRONTIER_EDGES: usize = 50_000;
        if frontier.is_empty() {
            return Ok(Vec::new());
        }
        budget()?;
        let (join_col, next_col) = if inbound {
            ("e.dst_hash", "e.src_hash")
        } else {
            ("e.src_hash", "e.dst_hash")
        };
        let prod_sql = if prod_only {
            format!(
                " AND next_n.is_test=0 AND next_n.generated=0 AND {}",
                not_archived_sql("next_p.path")
            )
        } else {
            String::new()
        };
        let mut edges = Vec::new();
        Self::for_each_id_chunk(frontier, |chunk, placeholders| {
            let sql = format!(
                "SELECT e.src_hash,e.dst_hash,e.kind,ep.path,e.line,e.occurrence_count,next_n.details \
                 FROM edges e JOIN nodes next_n ON next_n.node_hash={next_col} \
                 JOIN path_dictionary next_p ON next_p.path_id=next_n.path_id \
                 JOIN path_dictionary ep ON ep.path_id=e.path_id \
                 WHERE {join_col} IN ({placeholders}) AND e.kind NOT IN({NON_DEP_EDGES}){prod_sql} \
                 ORDER BY e.src_hash,e.dst_hash,e.kind,e.line"
            );
            let params: Vec<&dyn ToSql> = chunk.iter().map(|id| id as &dyn ToSql).collect();
            let mut stmt = self.0.prepare(&sql)?;
            for row in stmt.query_map(params.as_slice(), |r| {
                Ok(RawGraphEdge {
                    src: r.get(0)?,
                    dst: r.get(1)?,
                    kind: r.get(2)?,
                    path: r.get(3)?,
                    line: r.get(4)?,
                    occurrence_count: r.get(5)?,
                    next_details: r.get(6)?,
                })
            })? {
                budget()?;
                let edge = row?;
                if prod_only && is_non_prod_raw(&edge.next_details) {
                    continue;
                }
                edges.push(edge);
                ensure!(
                    edges.len() <= MAX_FRONTIER_EDGES,
                    "graph traversal exceeds frontier edge budget; select a narrower symbol"
                );
            }
            Ok(())
        })?;
        budget()?;
        Ok(edges)
    }

    fn analyze_pagerank_graph(
        &self,
        max_nodes: usize,
        max_edges: usize,
        budget: &BudgetCheck<'_>,
    ) -> Result<PageRankGraph> {
        let sql = format!(
            "SELECT DISTINCT e.src_hash,e.dst_hash FROM edges e JOIN nodes s ON s.node_hash=e.src_hash JOIN nodes d ON d.node_hash=e.dst_hash \
             WHERE e.kind NOT IN({NON_DEP_EDGES}) AND e.src_hash!=e.dst_hash AND s.is_test=0 AND s.generated=0 AND s.kind NOT IN('document','invariant') \
             AND d.is_test=0 AND d.generated=0 AND d.kind NOT IN('document','invariant') ORDER BY e.src_hash,e.dst_hash"
        );
        let mut stmt = self.0.prepare(&sql)?;
        let mut edges = Vec::new();
        let mut connected = HashSet::new();
        for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
            budget()?;
            let (src, dst) = row?;
            edges.push((src, dst));
            ensure!(
                edges.len() <= max_edges,
                "PageRank graph exceeds {max_edges} edge budget"
            );
            connected.insert(src);
            connected.insert(dst);
            ensure!(
                connected.len() <= max_nodes,
                "PageRank graph exceeds {max_nodes} node budget"
            );
        }
        let total_nodes: usize = self.0.query_row(
            "SELECT count(*) FROM nodes WHERE is_test=0 AND generated=0 AND kind NOT IN('document','invariant')",
            [],
            |r| Ok(usize::try_from(r.get::<_, i64>(0)?).unwrap_or(0)),
        )?;
        budget()?;
        Ok((edges, connected, total_nodes))
    }

    fn analyze_pagerank_nodes(
        &self,
        connected: &[i64],
        total_nodes: usize,
        max_nodes: usize,
        budget: &BudgetCheck<'_>,
    ) -> Result<Vec<RawAnalyzeNode>> {
        if total_nodes <= max_nodes {
            let sql = format!(
                "SELECT {NODE_COLS} FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id \
                 WHERE n.is_test=0 AND n.generated=0 AND n.kind NOT IN('document','invariant') ORDER BY n.node_hash"
            );
            load_nodes(self.0, &sql, &[], Some(max_nodes), true, budget)
        } else {
            let mut nodes = Vec::new();
            Self::for_each_id_chunk(connected, |chunk, placeholders| {
                let sql = format!(
                    "SELECT {NODE_COLS} FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id \
                     WHERE n.node_hash IN ({placeholders}) ORDER BY n.node_hash"
                );
                let params: Vec<&dyn ToSql> = chunk.iter().map(|id| id as &dyn ToSql).collect();
                nodes.extend(load_nodes(
                    self.0,
                    &sql,
                    &params,
                    Some(max_nodes),
                    true,
                    budget,
                )?);
                Ok(())
            })?;
            nodes.sort_by_key(|n| n.hash);
            Ok(nodes)
        }
    }

    fn analyze_score_files(
        &self,
        scope: &str,
        budget: &BudgetCheck<'_>,
    ) -> Result<Vec<(String, bool)>> {
        let (lower, upper) = path_bounds(scope);
        collect_rows(
            self.0,
            "SELECT path, generated FROM files WHERE status = 'indexed' AND (?1 = '' OR path = ?1 OR (path >= ?2 AND path < ?3)) ORDER BY path",
            &[&scope, &lower, &upper],
            Some(budget),
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0)),
        )
    }

    fn analyze_score_nodes(
        &self,
        scope: &str,
        budget: &BudgetCheck<'_>,
    ) -> Result<Vec<(String, String, bool, String)>> {
        let (lower, upper) = path_bounds(scope);
        collect_rows(
            self.0,
            "SELECT p.path, n.kind, n.is_test, n.details FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id WHERE n.generated = 0 AND (?1 = '' OR p.path = ?1 OR (p.path >= ?2 AND p.path < ?3))",
            &[&scope, &lower, &upper],
            Some(budget),
            |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0, r.get(3)?)),
        )
    }

    fn analyze_centrality_nodes(
        &self,
        scope: &str,
        budget: &BudgetCheck<'_>,
    ) -> Result<Vec<(i64, String)>> {
        let (lower, upper) = path_bounds(scope);
        collect_rows(
            self.0,
            "SELECT n.node_hash, p.path FROM nodes n JOIN path_dictionary p ON p.path_id = n.path_id WHERE n.is_test = 0 AND n.generated = 0 AND n.kind NOT IN ('document', 'invariant') AND (?1 = '' OR p.path = ?1 OR (p.path >= ?2 AND p.path < ?3))",
            &[&scope, &lower, &upper],
            Some(budget),
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }

    fn analyze_file_symbols(&self, path: &str) -> Result<Vec<RawOverlaySymbol>> {
        collect_rows(
            self.0,
            "SELECT n.node_hash,n.id,n.kind,n.name,p.path,n.line,n.end_line FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE p.path=?1 ORDER BY n.id",
            &[&path],
            None,
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )
    }

    fn analyze_overlay_meta(&self, key: &str) -> Result<Option<String>> {
        self.0
            .query_row("SELECT value FROM overlay_meta WHERE key=?1", [key], |r| {
                r.get(0)
            })
            .optional()
            .map_err(Into::into)
    }

    fn analyze_overlay_changed_files(&self, scope: &str) -> Result<BTreeMap<String, String>> {
        Ok(collect_rows(
            self.0,
            "SELECT path, status FROM overlay_changed_files ORDER BY path",
            &[],
            None,
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                ))
            },
        )?
        .into_iter()
        .filter(|(p, _)| path_in_scope(p, scope))
        .collect())
    }

    fn analyze_overlay_affected_owners(&self, scope: &str) -> Result<BTreeSet<String>> {
        Ok(collect_rows(
            self.0,
            "SELECT path FROM overlay_affected_owners ORDER BY path",
            &[],
            None,
            |r| r.get::<_, String>(0),
        )?
        .into_iter()
        .filter(|p| path_in_scope(p, scope))
        .collect())
    }

    fn analyze_summary(
        &self,
        target: &str,
        include_cycles: Option<bool>,
        options: &QueryOptions,
    ) -> Result<acdd_core::ports::code_client::analyze::SummaryAnalyzeView> {
        crate::reader::diagnostics::analyze_summary_paged(self.0, target, include_cycles, options)
    }

    fn query_overview(
        &self,
        lint: Option<&crate::lint_contract::ArchitectureConfig>,
        options: &QueryOptions,
    ) -> Result<Value> {
        crate::reader::codemap::search::overview_with_options(
            self.0,
            &crate::store::reader::OverviewOptions {
                aspects: None,
                lint,
                page: options,
            },
        )
    }

    fn query_inspect(
        &self,
        selector: &str,
        path: Option<&str>,
        options: &QueryOptions,
        coverage: CoverageOptions,
    ) -> Result<Value> {
        Ok(serde_json::to_value(
            crate::store::symbols::inspect_paged_response(
                self.0, selector, path, true, options, coverage,
            )?,
        )?)
    }

    fn query_explain(
        &self,
        selector: &str,
        path: Option<&str>,
        options: &QueryOptions,
        coverage: CoverageOptions,
    ) -> Result<Value> {
        Ok(serde_json::to_value(
            crate::store::symbols::explain_paged_response(
                self.0,
                selector,
                path,
                &crate::store::reader::ExplainOptions {
                    direction: crate::store::reader::ExplainDirection::Both,
                    show_doc: true,
                    page: options,
                },
                coverage,
            )?,
        )?)
    }

    fn query_sql(&self, sql: &str, options: &QueryOptions) -> Result<Value> {
        crate::reader::diagnostics::sql_paged(self.0, sql, options)
    }

    fn query_search(
        &self,
        query: &str,
        path: Option<&str>,
        options: &QueryOptions,
    ) -> Result<Value> {
        Ok(serde_json::to_value(
            crate::store::symbols::search_with_options(
                self.0,
                query,
                &crate::store::symbols::SearchOptions {
                    kind: None,
                    classification: None,
                    path,
                    include_docs: false,
                    exact: false,
                    page: options,
                },
            )?,
        )?)
    }
}

macro_rules! fwd_analyze_lattice {
    ($(fn $name:ident(&self $(, $arg:ident : $ty:ty)*) -> $ret:ty;)*) => {
        impl AnalyzeLattice for Connection {
            $(fn $name(&self $(, $arg: $ty)*) -> $ret { SqliteLattice(self).$name($($arg),*) })*
        }
        impl AnalyzeLattice for OwnedSqliteLattice {
            $(fn $name(&self $(, $arg: $ty)*) -> $ret { SqliteLattice(&self.0).$name($($arg),*) })*
        }
        impl AnalyzeLattice for crate::store::reader::open::LockedConnection {
            $(fn $name(&self $(, $arg: $ty)*) -> $ret { SqliteLattice(self).$name($($arg),*) })*
        }
    };
}

fwd_analyze_lattice! {
    fn analyze_nodes_in_scope(&self, scope: &str, max_nodes: Option<usize>, prod_only: bool, budget: &BudgetCheck<'_>) -> Result<Vec<RawAnalyzeNode>>;
    fn analyze_nodes_by_hashes(&self, hashes: &[i64], budget: &BudgetCheck<'_>) -> Result<BTreeMap<i64, RawAnalyzeNode>>;
    fn analyze_boundary_edges(&self, scope: &str, budget: &BudgetCheck<'_>) -> Result<Vec<RawBoundaryEdge>>;
    fn analyze_boundary_deps(&self, scope: &str, budget: &BudgetCheck<'_>) -> Result<Vec<(String, String, String)>>;
    fn analyze_static_file_pairs(&self, paths: &BTreeSet<String>, budget: &BudgetCheck<'_>) -> Result<HashSet<(String, String)>>;
    fn analyze_shared_callee_siblings(&self, changed_paths: &[String]) -> Result<Vec<(String, String, usize)>>;
    fn analyze_called_targets(&self, calls_kind: &str, budget: &BudgetCheck<'_>) -> Result<HashSet<i64>>;
    fn analyze_entrypoint_candidates(&self, budget: &BudgetCheck<'_>) -> Result<Vec<RawAnalyzeNode>>;
    fn analyze_frontier_edges(&self, frontier: &[i64], inbound: bool, prod_only: bool, budget: &BudgetCheck<'_>) -> Result<Vec<RawGraphEdge>>;
    fn analyze_pagerank_graph(&self, max_nodes: usize, max_edges: usize, budget: &BudgetCheck<'_>) -> Result<PageRankGraph>;
    fn analyze_pagerank_nodes(&self, connected: &[i64], total_nodes: usize, max_nodes: usize, budget: &BudgetCheck<'_>) -> Result<Vec<RawAnalyzeNode>>;
    fn analyze_score_files(&self, scope: &str, budget: &BudgetCheck<'_>) -> Result<Vec<(String, bool)>>;
    fn analyze_score_nodes(&self, scope: &str, budget: &BudgetCheck<'_>) -> Result<Vec<(String, String, bool, String)>>;
    fn analyze_centrality_nodes(&self, scope: &str, budget: &BudgetCheck<'_>) -> Result<Vec<(i64, String)>>;
    fn analyze_file_symbols(&self, path: &str) -> Result<Vec<RawOverlaySymbol>>;
    fn analyze_overlay_meta(&self, key: &str) -> Result<Option<String>>;
    fn analyze_overlay_changed_files(&self, scope: &str) -> Result<BTreeMap<String, String>>;
    fn analyze_overlay_affected_owners(&self, scope: &str) -> Result<BTreeSet<String>>;
    fn analyze_summary(&self, target: &str, include_cycles: Option<bool>, options: &QueryOptions) -> Result<acdd_core::ports::code_client::analyze::SummaryAnalyzeView>;
    fn query_overview(&self, lint: Option<&crate::lint_contract::ArchitectureConfig>, options: &QueryOptions) -> Result<Value>;
    fn query_inspect(&self, selector: &str, path: Option<&str>, options: &QueryOptions, coverage: CoverageOptions) -> Result<Value>;
    fn query_explain(&self, selector: &str, path: Option<&str>, options: &QueryOptions, coverage: CoverageOptions) -> Result<Value>;
    fn query_sql(&self, sql: &str, options: &QueryOptions) -> Result<Value>;
    fn query_search(&self, query: &str, path: Option<&str>, options: &QueryOptions) -> Result<Value>;
}
