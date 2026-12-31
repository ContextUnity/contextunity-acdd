use crate::models::{
    stable_hash64,
    tags::{EdgeKind, NodeKind},
};
use crate::store::lattice::LatticeView;
use crate::store::paging;
use crate::store::reader::projection;
use crate::store::reader::selectors::escape_like;
use acdd_core::contracts::facts::TestRole;
use acdd_core::ports::code_client::common::{
    CodePageView, ReachingTestConnectionView, ReachingTestView, VerifiedCallPathNodeView,
};
use acdd_core::ports::code_client::graph::TestsQueryView;
use acdd_core::response::{Detail, QueryOptions};
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const MAX_CALL_GRAPH_NODES: usize = 20_000;
const MAX_CALL_GRAPH_EDGES_PER_FRONTIER: usize = 20_000;
const MAX_CALL_GRAPH_DEPTH: usize = 128;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
struct NodeKey {
    path: String,
    line: i64,
    id: String,
}
#[derive(Clone, Debug)]
struct CallNode {
    hash: i64,
    id: String,
    name: String,
    path: String,
    line: i64,
    is_test: bool,
    test_role: Option<TestRole>,
}

impl CallNode {
    fn key(&self) -> NodeKey {
        NodeKey {
            path: self.path.clone(),
            line: self.line,
            id: self.id.clone(),
        }
    }
}

#[derive(Clone, Debug)]
struct CallPath {
    hashes: Vec<i64>,
    nodes: Vec<NodeKey>,
    edges: Vec<(String, i64)>,
}

impl CallPath {
    /// This path grown by one call edge: `node` is prepended when walking inbound (caller side) and appended otherwise.
    fn extended(&self, node: &CallNode, edge: (String, i64), inbound: bool) -> Self {
        let mut path = self.clone();
        if inbound {
            path.hashes.insert(0, node.hash);
            path.nodes.insert(0, node.key());
            path.edges.insert(0, edge);
        } else {
            path.hashes.push(node.hash);
            path.nodes.push(node.key());
            path.edges.push(edge);
        }
        path
    }

    fn precedes(&self, other: &Self) -> bool {
        (&self.nodes, &self.edges) < (&other.nodes, &other.edges)
    }
}

fn call_node(row: &Value) -> Result<CallNode> {
    Ok(CallNode {
        hash: row["hash"]
            .as_i64()
            .context("invalid call graph node hash")?,
        id: row["id"]
            .as_str()
            .context("invalid call graph node id")?
            .to_owned(),
        name: row["name"]
            .as_str()
            .context("invalid call graph node name")?
            .to_owned(),
        path: row["path"]
            .as_str()
            .context("invalid call graph node path")?
            .to_owned(),
        line: row["line"]
            .as_i64()
            .context("invalid call graph node line")?,
        is_test: row["is_test"].as_i64() == Some(1),
        test_role: row["test_role"].as_str().and_then(TestRole::parse),
    })
}

fn selected_call_node(lattice: &dyn LatticeView, hash: i64) -> Result<CallNode> {
    let hash_s = hash.to_string();
    let rows = lattice.query_rows_str(
        "SELECT n.node_hash AS hash,n.id,n.name,p.path,n.line,n.is_test,json_extract(n.details,'$.test_role') AS test_role FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE n.node_hash=?1",
        &[&hash_s],
        1,
    )?;
    call_node(
        rows.first()
            .context("selected symbol disappeared from the index")?,
    )
}

/// Reads one breadth-first call-edge layer from `frontier`, failing closed beyond the per-frontier edge budget.
fn expand_frontier(
    lattice: &dyn LatticeView,
    frontier: &[i64],
    inbound: bool,
) -> Result<Vec<Value>> {
    let frontier_json = serde_json::to_string(frontier)?;
    let (next_hash, current_hash) = if inbound {
        ("e.src_hash", "e.dst_hash")
    } else {
        ("e.dst_hash", "e.src_hash")
    };
    let sql = format!(
        "SELECT {next_hash} AS hash,{current_hash} AS parent_hash,min(e.line) AS edge_line,ep.path AS edge_path,n.id,n.name,p.path,n.line,n.is_test,json_extract(n.details,'$.test_role') AS test_role FROM edges e JOIN json_each(?1) frontier ON {current_hash}=CAST(frontier.value AS INTEGER) JOIN nodes n ON n.node_hash={next_hash} JOIN path_dictionary p ON p.path_id=n.path_id JOIN path_dictionary ep ON ep.path_id=e.path_id WHERE e.kind='{}' GROUP BY {next_hash},{current_hash},ep.path ORDER BY p.path,n.line,n.id,edge_line,edge_path LIMIT {}",
        EdgeKind::Calls.as_str(),
        MAX_CALL_GRAPH_EDGES_PER_FRONTIER + 1
    );
    let expanded = lattice.query_rows_str(
        &sql,
        &[&frontier_json],
        MAX_CALL_GRAPH_EDGES_PER_FRONTIER + 1,
    )?;
    if expanded.len() > MAX_CALL_GRAPH_EDGES_PER_FRONTIER {
        bail!(
            "verified test call graph exceeds the per-frontier budget; narrow the selected symbol or path"
        );
    }
    Ok(expanded)
}

/// Keeps, per unvisited node reached by `expanded`, the deterministically preferred path extending a known parent path.
fn best_next_paths(
    expanded: Vec<Value>,
    visited: &HashSet<i64>,
    paths: &HashMap<i64, CallPath>,
    inbound: bool,
) -> Result<HashMap<i64, (CallNode, CallPath)>> {
    let mut next_paths: HashMap<i64, (CallNode, CallPath)> = HashMap::new();
    for row in expanded {
        let candidate_node = call_node(&row)?;
        if visited.contains(&candidate_node.hash) {
            continue;
        }
        let parent_hash = row["parent_hash"]
            .as_i64()
            .context("invalid call graph parent hash")?;
        let parent_path = paths
            .get(&parent_hash)
            .context("call graph frontier lost its path")?;
        let edge = (
            row["edge_path"]
                .as_str()
                .context("invalid call edge path")?
                .to_owned(),
            row["edge_line"]
                .as_i64()
                .context("invalid call edge line")?,
        );
        let candidate = parent_path.extended(&candidate_node, edge, inbound);
        match next_paths.entry(candidate_node.hash) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert((candidate_node, candidate));
            }
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                if candidate.precedes(&entry.get().1) {
                    entry.insert((candidate_node, candidate));
                }
            }
        }
    }
    Ok(next_paths)
}

fn call_paths(
    lattice: &dyn LatticeView,
    selected_hash: i64,
    inbound: bool,
) -> Result<(HashMap<i64, CallNode>, HashMap<i64, CallPath>)> {
    let selected = selected_call_node(lattice, selected_hash)?;
    let root_path = CallPath {
        hashes: vec![selected.hash],
        nodes: vec![selected.key()],
        edges: Vec::new(),
    };
    let mut nodes = HashMap::from([(selected.hash, selected)]);
    let mut paths = HashMap::from([(selected_hash, root_path)]);
    let mut visited = HashSet::from([selected_hash]);
    let mut frontier = vec![selected_hash];

    for depth in 0..MAX_CALL_GRAPH_DEPTH {
        if frontier.is_empty() {
            return Ok((nodes, paths));
        }
        let expanded = expand_frontier(lattice, &frontier, inbound)?;
        let next_paths = best_next_paths(expanded, &visited, &paths, inbound)?;
        if paths.len().saturating_add(next_paths.len()) > MAX_CALL_GRAPH_NODES {
            bail!(
                "verified test call graph exceeds the node budget; narrow the selected symbol or path"
            );
        }
        frontier = next_paths.keys().copied().collect();
        frontier.sort_by_key(|hash| next_paths.get(hash).map(|(node, _)| node.key()));
        for (hash, (node, path)) in next_paths {
            visited.insert(hash);
            nodes.insert(hash, node);
            paths.insert(hash, path);
        }
        if depth + 1 == MAX_CALL_GRAPH_DEPTH && !frontier.is_empty() {
            bail!(
                "verified test call graph exceeds the depth budget; narrow the selected symbol or path"
            );
        }
    }
    Ok((nodes, paths))
}

fn row_to_reaching_test(row: &Value, connection: ReachingTestConnectionView) -> ReachingTestView {
    ReachingTestView {
        id: row["id"].as_str().unwrap_or_default().to_owned(),
        kind: row["kind"].as_str().unwrap_or_default().to_owned(),
        name: row["name"].as_str().unwrap_or_default().to_owned(),
        qualname: row["qualname"].as_str().unwrap_or_default().to_owned(),
        path: row["path"].as_str().unwrap_or_default().to_owned(),
        line: row["line"].as_i64().unwrap_or(0),
        end_line: row["end_line"].as_i64(),
        language: row["language"].as_str().map(str::to_owned),
        test_role: row["test_role"].as_str().map(str::to_owned),
        connection,
    }
}

fn page_call_nodes(
    lattice: &dyn LatticeView,
    available_nodes: &HashMap<i64, CallNode>,
    candidates: &[(i64, CallPath)],
    options: &QueryOptions,
    generation: &str,
    selected_path: &str,
    compact: bool,
) -> Result<CodePageView<ReachingTestView>> {
    let total = candidates.len();
    let page = candidates
        .iter()
        .skip(options.offset)
        .take(options.limit)
        .collect::<Vec<_>>();
    let hashes = page.iter().map(|(hash, _)| *hash).collect::<Vec<_>>();
    let serialized = serde_json::to_string(&hashes)?;
    let columns = projection::nodes_with_path("n", options.detail, "p.path");
    let sql = format!(
        "SELECT {columns},json_extract(n.details,'$.test_role') AS test_role FROM json_each(?1) requested JOIN nodes n ON n.node_hash=CAST(requested.value AS INTEGER) JOIN path_dictionary p ON p.path_id=n.path_id ORDER BY CAST(requested.key AS INTEGER)"
    );
    let raw_items = lattice.query_rows_str(&sql, &[&serialized], options.limit)?;
    let mut items = Vec::with_capacity(raw_items.len());
    for (item, (_hash, path)) in raw_items.iter().zip(page) {
        let call_path = path
            .nodes
            .iter()
            .map(|key| key.id.clone())
            .collect::<Vec<_>>();
        let verified_call_path_nodes = path
            .hashes
            .iter()
            .zip(&path.nodes)
            .map(|(hash, key)| {
                let verified = available_nodes.get(hash);
                VerifiedCallPathNodeView {
                    id: key.id.clone(),
                    name: verified.map(|v| v.name.clone()),
                    path: key.path.clone(),
                    line: key.line,
                    test_role: verified
                        .and_then(|v| v.test_role.as_ref())
                        .map(|r| r.as_str().to_owned()),
                }
            })
            .collect::<Vec<_>>();
        let direct = path.hashes.len() == 2;
        let item_path = item["path"].as_str().unwrap_or_default();
        let connection_path = if direct {
            path.edges
                .first()
                .map(|(edge_path, _)| edge_path.as_str())
                .filter(|edge_path| {
                    !(compact && (*edge_path == selected_path || *edge_path == item_path))
                })
                .map(str::to_owned)
        } else {
            None
        };
        let connection = ReachingTestConnectionView {
            relation: if direct { "direct" } else { "transitive" }.to_owned(),
            call_path: Some(call_path),
            verified_call_path_nodes: Some(verified_call_path_nodes),
            edge_kind: direct.then(|| EdgeKind::Calls.as_str().to_owned()),
            path: connection_path,
        };
        items.push(row_to_reaching_test(item, connection));
    }
    Ok(paging::page_view(items, total, options, generation))
}

fn admit_test_mapping(lattice: &dyn LatticeView, id: &str, inbound: bool) -> Result<()> {
    let hash_s = stable_hash64(id).to_string();
    let seeds = lattice.query_count_str(
        &format!(
            "SELECT count(*) FROM edges WHERE src_hash=?1 AND kind='{}'",
            EdgeKind::Contains.as_str(),
        ),
        &[&hash_s],
    )?;
    let dependencies =
        crate::spectrum::traversal::impact::immediate_links(lattice, id, inbound, false)?;
    let immediate = seeds.saturating_add(dependencies);
    if immediate > 1000 {
        bail!(
            "test mapping from {id} starts with {immediate} direct graph links before its bounded exact-call graph walk. Select a narrower module or symbol; reducing limit alone does not reduce traversal work"
        );
    }
    Ok(())
}

pub(crate) use crate::store::lattice::verified_calls_covered_cte;

/// Returns `node_hash`es transitively reached from verified `test_case` nodes via static `calls` edges (no lexical fallback).
pub fn verified_calls_covered_hashes(
    lattice: &dyn LatticeView,
    candidates: Option<&[i64]>,
) -> Result<HashSet<i64>> {
    if candidates.is_some_and(<[i64]>::is_empty) {
        return Ok(HashSet::new());
    }
    let mut covered = HashSet::new();
    lattice.with_budget(
        acdd_core::contracts::limits::QueryBudgetClass::Interactive,
        &mut |check| {
            check()?;
            covered = lattice.verified_covered_hashes()?;
            Ok(())
        },
    )?;
    // The covered set is computed once; membership is a hash probe, not a join per candidate.
    if let Some(candidates) = candidates {
        let wanted: HashSet<i64> = candidates.iter().copied().collect();
        covered.retain(|hash| wanted.contains(hash));
    }
    Ok(covered)
}

/// Splits a symbol name into lowercase alphanumeric words at case and punctuation boundaries.
fn name_words(name: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    for ch in name.chars() {
        if ch.is_uppercase() && !current.is_empty() {
            words.push(std::mem::take(&mut current));
        }
        if ch.is_alphanumeric() {
            current.push(ch.to_ascii_lowercase());
        } else if !current.is_empty() {
            words.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

/// Name-based test-case search used when the call graph reaches no covering test; hits carry `lexical_fallback`.
fn lexical_test_candidates(
    lattice: &dyn LatticeView,
    name: &str,
    id: &str,
    options: &QueryOptions,
) -> Result<CodePageView<ReachingTestView>> {
    let words = name_words(name);
    let snake = escape_like(&words.join("_"));
    let lexical_query = if words.len() > 1 {
        let all_words = words
            .iter()
            .map(|w| format!("\"{w}\""))
            .collect::<Vec<_>>()
            .join(" AND ");
        format!("\"{name}\" OR ({all_words})")
    } else {
        format!("\"{name}\"")
    };
    let raw = lattice.query_page_str(
        &format!(
            "SELECT {},json_extract(n.details,'$.test_role') AS test_role FROM node_search JOIN nodes n ON n.node_hash=node_search.rowid JOIN path_dictionary p ON p.path_id=n.path_id JOIN files f ON f.path=p.path WHERE node_search MATCH ?1 AND n.is_test=1 AND json_extract(n.details,'$.test_role')='test_case' AND f.is_test=1 AND n.kind IN('{}','{}','{}','{}') AND n.id!=?2 AND (n.name=?3 COLLATE NOCASE OR n.name=('test_'||?3) COLLATE NOCASE OR n.name LIKE ('%'||?4||'%') ESCAPE '\\' OR f.path LIKE ('%'||?4||'%') ESCAPE '\\') ORDER BY bm25(node_search),p.path,n.line,n.id",
            projection::nodes_with_path("n", options.detail, "p.path"),
            NodeKind::Function.as_str(),
            NodeKind::Method.as_str(),
            NodeKind::Class.as_str(),
            NodeKind::Struct.as_str(),
        ),
        &[&lexical_query, id, name, &snake],
        options,
    )?;
    let items = raw["items"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|row| {
                    row_to_reaching_test(
                        row,
                        ReachingTestConnectionView {
                            relation: "lexical_fallback".to_owned(),
                            call_path: None,
                            verified_call_path_nodes: None,
                            edge_kind: None,
                            path: None,
                        },
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let total = usize::try_from(raw["total"].as_u64().unwrap_or(0)).unwrap_or(usize::MAX);
    let generation = raw["generation"].as_str().unwrap_or_default();
    Ok(paging::page_view(items, total, options, generation))
}

/// Discovers test cases covering or covered by symbols matching selector.
pub fn tests_paged_with_path(
    lattice: &dyn LatticeView,
    selector: &str,
    path: Option<&str>,
    direction: &str,
    options: &QueryOptions,
) -> Result<TestsQueryView> {
    let inbound = match direction {
        "inbound" => true,
        "outbound" => false,
        _ => bail!("direction must be inbound or outbound"),
    };
    let generation = lattice.generation(options)?;
    let node = lattice.select_detail_with_path(selector, path, options.detail)?;
    let id = node.id.as_str();
    let id_hash = stable_hash64(id);
    admit_test_mapping(lattice, id, inbound)?;
    let node_path = node.path.as_str();
    let start_line = node.line;
    let end_line = node.end_line.unwrap_or(i64::MAX);

    let unresolved_count = lattice.unresolved_coverage_count(node_path, start_line, end_line)?;

    let (available_nodes, paths) = call_paths(lattice, id_hash, inbound)?;
    let mut candidates = paths
        .into_iter()
        .filter_map(|(hash, call_path)| {
            let node = available_nodes.get(&hash)?;
            let include = if inbound {
                node.is_test && node.test_role == Some(TestRole::TestCase)
            } else {
                !node.is_test
            };
            (include && hash != id_hash).then_some((hash, call_path))
        })
        .collect::<Vec<_>>();
    candidates.sort_by(|(left_hash, left), (right_hash, right)| {
        (left.hashes.len(), &left.nodes, &left.edges, left_hash).cmp(&(
            right.hashes.len(),
            &right.nodes,
            &right.edges,
            right_hash,
        ))
    });
    let mut nodes = page_call_nodes(
        lattice,
        &available_nodes,
        &candidates,
        options,
        &generation,
        node_path,
        options.detail == Detail::Compact,
    )?;
    let mut discovery_method = "graph";
    if inbound && nodes.total == 0 {
        let fallback = lexical_test_candidates(lattice, &node.name, id, options)?;
        if fallback.total > 0 {
            discovery_method = "lexical_fallback";
        }
        nodes = fallback;
    }
    let scope_note = if unresolved_count > 0 {
        format!(
            "indexed static dependencies; {unresolved_count} unresolved reference(s) within symbol scope may conceal dynamic test callers"
        )
    } else {
        "indexed static dependencies; no unresolved references in symbol scope".to_string()
    };
    Ok(TestsQueryView {
        selector: node,
        direction: direction.to_owned(),
        nodes,
        discovery_method: discovery_method.to_owned(),
        unresolved_references: unresolved_count as u64,
        scope: scope_note,
    })
}

/// Batches transitive verified `calls` covering `test_case` discovery across multiple file paths in one query.
pub(crate) fn batch_verified_covering_tests_for_paths(
    lattice: &dyn LatticeView,
    paths: &[String],
    max_per_path: usize,
) -> Result<std::collections::BTreeMap<String, Vec<String>>> {
    lattice.covering_tests_for_paths(paths, max_per_path)
}
