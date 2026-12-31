//! Hybrid live-overlay + code-map seam reachability (`code.seam`): the single owner of seam BFS,
//! seam edge kinds, and indexed-target hydration.

use crate::models::tags::{EdgeKind, NodeKind};
use crate::models::{Graph, Node};
use crate::store::reader::SymbolSelector;
use crate::store::source::LiveSourceOverlay;
use acdd_core::path_policy::{normalize_rel_path, WorkspacePathPolicy};
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::LazyLock;

/// Maximum call/import hops searched from a test start to the admitted scope.
pub const MAX_SEAM_HOPS: usize = 8;
/// Maximum live-parsed files a seam check keeps in its overlay.
pub const MAX_SEAM_CONTEXT_FILES: usize = 128;
const MAX_DB_HYDRATE_FILES: usize = 64;

/// Edge kinds that count as seam reachability (shared by live and indexed hops).
pub(crate) const SEAM_EDGE_KINDS: &[EdgeKind] = &[
    EdgeKind::Calls,
    EdgeKind::PossibleCalls,
    EdgeKind::Imports,
    EdgeKind::Implements,
    EdgeKind::Overrides,
    EdgeKind::Inherits,
    EdgeKind::References,
    EdgeKind::Handles,
    EdgeKind::Mutates,
    EdgeKind::Decorates,
];

/// SQL `IN (...)` list of [`SEAM_EDGE_KINDS`] for `CodeMapReader::seam_edges`.
pub(crate) fn seam_edge_kinds_sql() -> &'static str {
    static SQL: LazyLock<String> = LazyLock::new(|| {
        SEAM_EDGE_KINDS
            .iter()
            .map(|kind| format!("'{}'", kind.as_str()))
            .collect::<Vec<_>>()
            .join(", ")
    });
    &SQL
}

/// Directed edge projected from the code-map database for seam analysis.
#[derive(Debug, Clone)]
pub struct DbSeamEdge {
    pub kind: String,
    pub dst_id: crate::models::SymbolNodeId,
    pub dst_path: String,
    pub dst_kind: String,
    pub dst_name: String,
    pub dst_qualname: String,
    pub dst_is_test: bool,
}

/// Indexed seam-edge and digest lookups (implemented by `CodeMapReader`; keeps `db/traversal` free of
/// the `db/facade` layer).
pub trait SeamIndex {
    /// Outbound seam edges from `src_path`, optionally filtered by `src_qualname`.
    fn seam_edges(&self, src_path: &str, src_qualname: Option<&str>) -> Result<Vec<DbSeamEdge>>;
    /// Indexed SHA-256 digest of `rel_path`, if present.
    fn file_digest(&self, rel_path: &str) -> Option<String>;
}

/// Inputs for [`evaluate_seam_reachability`].
pub struct SeamReachabilityRequest<'a> {
    /// Verified live worktree facts and digests.
    pub overlay: &'a LiveSourceOverlay,
    /// Graph linked over `overlay.facts()`.
    pub graph: &'a Graph,
    /// Indexed code map; `None` for cold worktrees without a database.
    pub reader: Option<&'a dyn SeamIndex>,
    /// Workspace path policy deciding scope admission.
    pub policy: &'a WorkspacePathPolicy,
    /// Resolved test start symbols.
    pub test_starts: &'a [Node],
    /// Admitted scope globs the walk must reach.
    pub admitted_scope: &'a [String],
    /// Optional symbol selector the reached node must match.
    pub target_symbol: Option<&'a str>,
}

/// Result of a seam reachability walk.
pub enum SeamReachabilityOutcome {
    /// A production symbol in scope was reached; `trace` lists `path::qualname` hops from the test start.
    Reached { trace: Vec<String> },
    /// No path within [`MAX_SEAM_HOPS`]; `discovered_edges` are the traversed edge labels.
    Unreached { discovered_edges: BTreeSet<String> },
}

struct Item {
    path: String,
    qualname: String,
    node_id: crate::models::SymbolNodeId,
    depth: usize,
    trace: Vec<String>,
}

struct Dst<'a> {
    id: &'a str,
    path: &'a str,
    name: &'a str,
    qualname: &'a str,
    kind: &'a str,
    is_test: bool,
}

struct Walk<'a> {
    req: &'a SeamReachabilityRequest<'a>,
    visited: BTreeSet<(String, String)>,
    queue: VecDeque<Item>,
    discovered: BTreeSet<String>,
}

impl Walk<'_> {
    fn push_start(&mut self, node: &Node) {
        if self
            .visited
            .insert((node.path.clone(), node.qualname.clone()))
        {
            self.queue.push_back(Item {
                path: node.path.clone(),
                qualname: node.qualname.clone(),
                node_id: crate::models::SymbolNodeId::new(node.id.clone()),
                depth: 0,
                trace: vec![format!("{}::{}", node.path, node.qualname)],
            });
        }
    }

    /// Records one edge; returns the full trace when `dst` is an admitted, selector-matching hit.
    fn step(&mut self, cur: &Item, edge_kind: &str, dst: &Dst<'_>) -> Option<Vec<String>> {
        let label = format!("{}::{}", dst.path, dst.qualname);
        self.discovered.insert(format!(
            "{}::{} -{edge_kind}-> {label}",
            cur.path, cur.qualname
        ));
        let target = self.req.target_symbol;
        let bare_module_import = edge_kind == EdgeKind::Imports.as_str()
            && dst.kind == NodeKind::Module.as_str()
            && target.is_none();
        let trace = || {
            let mut trace = cur.trace.clone();
            trace.push(label.clone());
            trace
        };
        if !dst.is_test
            && !bare_module_import
            && self
                .req
                .policy
                .is_scope_admitted(dst.path, self.req.admitted_scope)
            && target.is_none_or(|sym| SymbolSelector::new(sym).matches(dst.name, dst.qualname))
        {
            return Some(trace());
        }
        if self
            .visited
            .insert((dst.path.to_owned(), dst.qualname.to_owned()))
        {
            self.queue.push_back(Item {
                path: dst.path.to_owned(),
                qualname: dst.qualname.to_owned(),
                node_id: crate::models::SymbolNodeId::new(dst.id),
                depth: cur.depth + 1,
                trace: trace(),
            });
        }
        None
    }

    /// Expands `cur` over live linked-graph edges.
    fn expand_live(
        &mut self,
        cur: &Item,
        nodes_by_id: &BTreeMap<&str, &Node>,
    ) -> Option<Vec<String>> {
        let live_edges = self.req.graph.edges.iter().filter(|edge| {
            edge.src == cur.node_id
                && SEAM_EDGE_KINDS
                    .iter()
                    .any(|kind| kind.as_str() == edge.kind)
        });
        for edge in live_edges {
            let Some(dst) = nodes_by_id.get(edge.dst.as_str()) else {
                continue;
            };
            let dst = Dst {
                id: &dst.id,
                path: &dst.path,
                name: &dst.name,
                qualname: &dst.qualname,
                kind: dst.kind.as_str(),
                is_test: dst.is_test,
            };
            if let Some(trace) = self.step(cur, &edge.kind, &dst) {
                return Some(trace);
            }
        }
        None
    }

    /// Expands `cur` over indexed edges when its live digest still matches the index.
    fn expand_indexed(
        &mut self,
        cur: &Item,
        reader: &dyn SeamIndex,
        digest_matches: &mut BTreeMap<String, bool>,
    ) -> Result<Option<Vec<String>>> {
        let overlay = self.req.overlay;
        let mut verified = |path: &str| {
            *digest_matches
                .entry(path.to_owned())
                .or_insert_with(|| is_indexed_digest_current(overlay, reader, path))
        };
        if !verified(&cur.path) {
            return Ok(None);
        }
        for db_edge in reader.seam_edges(&cur.path, Some(&cur.qualname))? {
            let live_dst = overlay.facts().get(&db_edge.dst_path);
            // An indexed-only destination needs verified live bytes matching the index; denied
            // (sensitive, oversized, missing, escaping) destinations never enter the walk.
            if live_dst.is_none() && !verified(&db_edge.dst_path) {
                continue;
            }
            let dst_id = match live_dst {
                Some(live) => {
                    let by_qualname = |n: &&Node| n.qualname == db_edge.dst_qualname;
                    let Some(node) = live
                        .nodes
                        .iter()
                        .filter(by_qualname)
                        .find(|n| n.kind.as_str() == db_edge.dst_kind)
                        .or_else(|| live.nodes.iter().find(by_qualname))
                    else {
                        continue;
                    };
                    node.id.as_str()
                }
                None => db_edge.dst_id.as_str(),
            };
            let dst = Dst {
                id: dst_id,
                path: &db_edge.dst_path,
                name: &db_edge.dst_name,
                qualname: &db_edge.dst_qualname,
                kind: &db_edge.dst_kind,
                is_test: db_edge.dst_is_test,
            };
            if let Some(trace) = self.step(cur, &db_edge.kind, &dst) {
                return Ok(Some(trace));
            }
        }
        Ok(None)
    }
}

/// Walks seam edges from the test starts over the live linked graph, then over indexed edges of files
/// whose live digest still matches the index (stale indexed edges of modified files are suppressed).
pub fn evaluate_seam_reachability(
    req: &SeamReachabilityRequest<'_>,
) -> Result<SeamReachabilityOutcome> {
    let nodes_by_id: BTreeMap<&str, &Node> = req
        .overlay
        .facts()
        .values()
        .flat_map(|facts| facts.nodes.iter())
        .map(|node| (node.id.as_str(), node))
        .collect();
    let mut digest_matches: BTreeMap<String, bool> = BTreeMap::new();
    let mut walk = Walk {
        req,
        visited: BTreeSet::new(),
        queue: VecDeque::new(),
        discovered: BTreeSet::new(),
    };
    for start in req.test_starts {
        walk.push_start(start);
    }
    while let Some(cur) = walk.queue.pop_front() {
        if cur.depth >= MAX_SEAM_HOPS {
            continue;
        }
        let mut reached = walk.expand_live(&cur, &nodes_by_id);
        if reached.is_none() {
            if let Some(reader) = req.reader {
                reached = walk.expand_indexed(&cur, reader, &mut digest_matches)?;
            }
        }
        if let Some(trace) = reached {
            return Ok(SeamReachabilityOutcome::Reached { trace });
        }
    }
    Ok(SeamReachabilityOutcome::Unreached {
        discovered_edges: walk.discovered,
    })
}

fn is_indexed_digest_current(
    overlay: &LiveSourceOverlay,
    reader: &dyn SeamIndex,
    path: &str,
) -> bool {
    overlay.matches_indexed_digest(path, reader.file_digest(path).as_deref())
}

/// Loads into `overlay` the indexed seam-edge targets reachable from live files that differ from the
/// index, bounded by [`MAX_DB_HYDRATE_FILES`] and [`MAX_SEAM_CONTEXT_FILES`].
pub fn hydrate_modified_db_targets(
    overlay: &mut LiveSourceOverlay,
    reader: &dyn SeamIndex,
    policy: &WorkspacePathPolicy,
) {
    let mut visited: BTreeSet<String> = overlay
        .facts()
        .keys()
        .filter(|rel| !is_indexed_digest_current(overlay, reader, rel))
        .cloned()
        .collect();
    let mut queue: VecDeque<String> = visited.iter().cloned().collect();
    let mut hydrated = 0usize;
    while let Some(src) = queue.pop_front() {
        // allow-discard: seam hydration is best-effort
        for edge in reader.seam_edges(&src, None).unwrap_or_default() {
            if hydrated >= MAX_DB_HYDRATE_FILES || overlay.facts().len() >= MAX_SEAM_CONTEXT_FILES {
                return;
            }
            if let Some(norm) = normalize_rel_path(&edge.dst_path)
                .filter(|p| visited.insert(p.clone()) && policy.is_candidate_included(p))
            {
                let was_loaded = overlay.facts().contains_key(&norm);
                if overlay.load(&norm).is_some() && !was_loaded {
                    hydrated += 1;
                    queue.push_back(norm);
                }
            }
        }
    }
}
