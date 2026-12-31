//! Shared read-only [`AnalyzeLattice`] node/edge loaders and scope helpers for `spectrum::analyze`.

use crate::models::details::NodeDetailFlags;
use crate::store::lattice::view::{RawAnalyzeNode, RawGraphEdge};
use crate::store::lattice::{view::BudgetCheck, AnalyzeLattice};
use acdd_core::ports::code_client::common::CodeNodeRefView;
use acdd_core::response::QueryOptions;
use anyhow::Result;
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub(super) struct NodeSummary {
    pub(super) hash: i64,
    pub(super) id: String,
    pub(super) kind: String,
    pub(super) name: String,
    pub(super) qualname: String,
    pub(super) path: String,
    pub(super) line: i64,
    pub(super) end_line: i64,
    pub(super) language: String,
    pub(super) is_public: bool,
    pub(super) is_prod: bool,
    pub(super) entrypoint: Option<String>,
    pub(super) cognitive_complexity: Option<usize>,
}

impl From<RawAnalyzeNode> for NodeSummary {
    fn from(r: RawAnalyzeNode) -> Self {
        let flags = NodeDetailFlags::from_json(&r.details_raw);
        let is_prod = !r.is_test && !r.non_prod_file && !flags.has_cfg_test;
        Self {
            hash: r.hash,
            id: r.id,
            kind: r.kind,
            name: r.name,
            qualname: r.qualname,
            path: r.path,
            line: r.line,
            end_line: r.end_line,
            language: r.language,
            is_public: flags.is_public,
            is_prod,
            entrypoint: r.entrypoint,
            cognitive_complexity: r.cognitive_complexity.and_then(|v| usize::try_from(v).ok()),
        }
    }
}

impl NodeSummary {
    pub(super) fn loc(&self) -> usize {
        usize::try_from(self.end_line.saturating_sub(self.line).saturating_add(1)).unwrap_or(1)
    }

    pub(super) fn to_node_ref(&self) -> CodeNodeRefView {
        CodeNodeRefView {
            node_id: None,
            id: self.id.clone(),
            kind: self.kind.clone(),
            name: self.name.clone(),
            qualname: self.qualname.clone(),
            path_id: None,
            path: self.path.clone(),
            line: self.line,
            end_line: Some(self.end_line),
            is_test: None,
            language: Some(self.language.clone()),
            generated: None,
            details: None,
            node_hash: None,
            owner_path_id: None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) struct GraphEdge {
    pub(super) src: i64,
    pub(super) dst: i64,
    pub(super) kind: String,
    pub(super) path: String,
    pub(super) line: i64,
    pub(super) occurrence_count: i64,
}

pub(super) use crate::store::lattice::view::{is_non_prod_raw, path_in_scope};

pub(super) fn is_symbol_kind(kind: &str) -> bool {
    const NON_SYMBOLS: [&str; 8] = [
        "module",
        "document",
        "invariant",
        "namespace",
        "template_scope",
        "island_scope",
        "template_loader_root",
        "module_declaration",
    ];
    !NON_SYMBOLS.contains(&kind)
}

pub(super) fn resolve_indexed_scope(conn: &dyn AnalyzeLattice, target: &str) -> Result<String> {
    conn.resolve_scope(target)
}

pub(super) fn page_slice<'a, T>(items: &'a [T], options: &QueryOptions) -> &'a [T] {
    let start = options.offset.min(items.len());
    &items[start..items.len().min(start.saturating_add(options.limit))]
}

impl NodeSummary {
    pub(super) fn load_in_scope(
        conn: &dyn AnalyzeLattice,
        scope: &str,
        max_nodes: Option<usize>,
        prod_only: bool,
        budget: &BudgetCheck<'_>,
    ) -> Result<Vec<NodeSummary>> {
        Ok(conn
            .analyze_nodes_in_scope(scope, max_nodes, prod_only, budget)?
            .into_iter()
            .map(NodeSummary::from)
            .collect())
    }

    pub(super) fn load_by_hashes(
        conn: &dyn AnalyzeLattice,
        hashes: &[i64],
        budget: &BudgetCheck<'_>,
    ) -> Result<BTreeMap<i64, NodeSummary>> {
        Ok(conn
            .analyze_nodes_by_hashes(hashes, budget)?
            .into_iter()
            .map(|(h, r)| (h, NodeSummary::from(r)))
            .collect())
    }
}

impl GraphEdge {
    pub(super) fn fetch_frontier(
        conn: &dyn AnalyzeLattice,
        frontier: &[i64],
        inbound: bool,
        prod_only: bool,
        budget: &BudgetCheck<'_>,
    ) -> Result<Vec<GraphEdge>> {
        Ok(conn
            .analyze_frontier_edges(frontier, inbound, prod_only, budget)?
            .into_iter()
            .filter(|e: &RawGraphEdge| !prod_only || !is_non_prod_raw(&e.next_details))
            .map(|e| GraphEdge {
                src: e.src,
                dst: e.dst,
                kind: e.kind,
                path: e.path,
                line: e.line,
                occurrence_count: e.occurrence_count,
            })
            .collect())
    }
}
