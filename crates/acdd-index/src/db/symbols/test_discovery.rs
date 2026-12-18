use crate::db::paging;
use crate::db::reader::projection;
use crate::db::reader::{
    selectors::{escape_like, select_detail_with_path},
    sql::rows,
};
use crate::models::{
    stable_hash64,
    tags::{EdgeKind, NodeKind},
};
use acdd_core::contracts::facts::TestRole;
use acdd_core::response::{Detail, QueryOptions};
use anyhow::{bail, Context, Result};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{json, Value};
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

fn selected_call_node(conn: &Connection, hash: i64) -> Result<CallNode> {
    let rows = rows(
        conn,
        "SELECT n.node_hash AS hash,n.id,n.name,p.path,n.line,n.is_test,json_extract(n.details,'$.test_role') AS test_role FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE n.node_hash=?1",
        &[&hash],
        1,
    )?;
    call_node(
        rows.first()
            .context("selected symbol disappeared from the index")?,
    )
}

fn call_paths(
    conn: &Connection,
    selected_hash: i64,
    inbound: bool,
) -> Result<(HashMap<i64, CallNode>, HashMap<i64, CallPath>)> {
    let selected = selected_call_node(conn, selected_hash)?;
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
        let frontier_json = serde_json::to_string(&frontier)?;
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
        let expanded = rows(
            conn,
            &sql,
            &[&frontier_json],
            MAX_CALL_GRAPH_EDGES_PER_FRONTIER + 1,
        )?;
        if expanded.len() > MAX_CALL_GRAPH_EDGES_PER_FRONTIER {
            bail!(
                "verified test call graph exceeds the per-frontier budget; narrow the selected symbol or path"
            );
        }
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
            let mut hashes = Vec::with_capacity(parent_path.hashes.len() + 1);
            let mut node_keys = Vec::with_capacity(parent_path.nodes.len() + 1);
            let mut edges = Vec::with_capacity(parent_path.edges.len() + 1);
            if inbound {
                hashes.push(candidate_node.hash);
                hashes.extend(parent_path.hashes.iter().copied());
                node_keys.push(candidate_node.key());
                node_keys.extend(parent_path.nodes.iter().cloned());
                edges.push(edge);
                edges.extend(parent_path.edges.iter().cloned());
            } else {
                hashes.extend(parent_path.hashes.iter().copied());
                hashes.push(candidate_node.hash);
                node_keys.extend(parent_path.nodes.iter().cloned());
                node_keys.push(candidate_node.key());
                edges.extend(parent_path.edges.iter().cloned());
                edges.push(edge);
            }
            let candidate = CallPath {
                hashes,
                nodes: node_keys,
                edges,
            };
            let entry = next_paths.entry(candidate_node.hash);
            match entry {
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
        if paths.len().saturating_add(next_paths.len()) > MAX_CALL_GRAPH_NODES {
            bail!(
                "verified test call graph exceeds the node budget; narrow the selected symbol or path"
            );
        }
        frontier = next_paths.keys().copied().collect();
        frontier.sort_by_key(|hash| {
            next_paths
                .get(hash)
                .map(|(node, _)| node.key())
                .unwrap_or_else(|| NodeKey {
                    path: String::new(),
                    line: 0,
                    id: String::new(),
                })
        });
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

fn page_call_nodes(
    conn: &Connection,
    available_nodes: &HashMap<i64, CallNode>,
    candidates: &[(i64, CallPath)],
    options: &QueryOptions,
    generation: &str,
    selected_path: &str,
    compact: bool,
) -> Result<Value> {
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
    let mut items = rows(conn, &sql, &[&serialized], options.limit)?;
    for (item, (_hash, path)) in items.iter_mut().zip(page) {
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
                let mut node = json!({"id":key.id,"path":key.path,"line":key.line});
                if let Some(verified) = available_nodes.get(hash) {
                    node["name"] = json!(verified.name);
                    if let Some(role) = &verified.test_role {
                        node["test_role"] = json!(role);
                    }
                }
                node
            })
            .collect::<Vec<_>>();
        let direct = path.hashes.len() == 2;
        #[derive(Serialize)]
        struct CallConnectionDto<'a> {
            relation: &'static str,
            call_path: Vec<String>,
            verified_call_path_nodes: Vec<Value>,
            #[serde(skip_serializing_if = "Option::is_none")]
            edge_kind: Option<&'static str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            path: Option<&'a str>,
        }
        let item_path = item["path"].as_str().unwrap_or_default();
        let connection_path = if direct {
            path.edges
                .first()
                .map(|(edge_path, _)| edge_path.as_str())
                .filter(|edge_path| {
                    !(compact && (*edge_path == selected_path || *edge_path == item_path))
                })
        } else {
            None
        };
        let connection = CallConnectionDto {
            relation: if direct { "direct" } else { "transitive" },
            call_path,
            verified_call_path_nodes,
            edge_kind: direct.then_some(EdgeKind::Calls.as_str()),
            path: connection_path,
        };
        item["connection"] = serde_json::to_value(connection)?;
    }
    Ok(paging::value(items, total, options, generation))
}

fn admit_test_mapping(conn: &Connection, id: &str, inbound: bool) -> Result<()> {
    let seeds = paging::count(
        conn,
        &format!(
            "SELECT count(*) FROM edges WHERE src_hash=?1 AND kind='{}'",
            EdgeKind::Contains.as_str(),
        ),
        &[&stable_hash64(id)],
    )?;
    let dependencies = crate::db::traversal::impact::immediate_links(conn, id, inbound, false)?;
    let immediate = seeds.saturating_add(dependencies);
    if immediate > 1000 {
        bail!(
            "test mapping from {id} starts with {immediate} direct graph links before its bounded exact-call graph walk. Select a narrower module or symbol; reducing limit alone does not reduce traversal work"
        );
    }
    Ok(())
}

/// SQL `WITH RECURSIVE` CTE defining `covered(node_hash)` via static `calls` edges from `test_case` nodes.
pub(crate) fn verified_calls_covered_cte() -> String {
    format!(
        "WITH RECURSIVE covered(node_hash) AS (\
         SELECT n.node_hash FROM nodes n WHERE n.is_test=1 AND json_extract(n.details,'$.test_role')='{}' \
         UNION SELECT e.dst_hash FROM edges e JOIN covered c ON c.node_hash=e.src_hash WHERE e.kind='{}')",
        TestRole::TestCase.as_str(),
        EdgeKind::Calls.as_str(),
    )
}

/// Returns `node_hash`es transitively reached from verified `test_case` nodes via static `calls` edges (no lexical fallback).
pub fn verified_calls_covered_hashes(
    conn: &Connection,
    candidates: Option<&[i64]>,
) -> Result<HashSet<i64>> {
    if candidates.is_some_and(<[i64]>::is_empty) {
        return Ok(HashSet::new());
    }
    let _budget = paging::QueryBudget::new(conn);
    let cte = verified_calls_covered_cte();
    let (sql, param) = match candidates {
        Some(h) => (format!("{cte} SELECT c.node_hash FROM covered c JOIN json_each(?1) cand ON c.node_hash=CAST(cand.value AS INTEGER)"), Some(serde_json::to_string(h)?)),
        None => (format!("{cte} SELECT node_hash FROM covered"), None),
    };
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(param.iter()), |r| {
        r.get::<_, i64>(0)
    })?;
    rows.collect::<rusqlite::Result<HashSet<_>>>()
        .map_err(Into::into)
}

/// Discovers test cases covering or covered by symbols matching selector.
pub fn tests_paged_with_path(
    conn: &Connection,
    selector: &str,
    path: Option<&str>,
    direction: &str,
    options: &QueryOptions,
) -> Result<Value> {
    let inbound = match direction {
        "inbound" => true,
        "outbound" => false,
        _ => bail!("direction must be inbound or outbound"),
    };
    let generation = paging::generation(conn, options)?;
    let node = select_detail_with_path(conn, selector, path, options.detail)?;
    let id = node["id"].as_str().context("invalid node id")?;
    let id_hash = stable_hash64(id);
    admit_test_mapping(conn, id, inbound)?;
    let path = node["path"].as_str().unwrap_or("");
    let start_line = node["line"].as_i64().unwrap_or(0);
    let end_line = node["end_line"].as_i64().unwrap_or(i64::MAX);

    let unresolved_count: usize = conn
        .query_row(
            "SELECT count(*) FROM resolution_coverage WHERE status IN('unresolved','ambiguous') AND path_id=(SELECT path_id FROM path_dictionary WHERE path=?1) AND line BETWEEN ?2 AND ?3",
            rusqlite::params![path, start_line, end_line],
            |r| r.get(0),
        )
        .unwrap_or(0);

    let (available_nodes, paths) = call_paths(conn, id_hash, inbound)?;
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
        conn,
        &available_nodes,
        &candidates,
        options,
        &generation,
        path,
        options.detail == Detail::Compact,
    )?;
    let mut discovery_method = "graph";
    if inbound && nodes["total"].as_u64() == Some(0) {
        let name = node["name"].as_str().unwrap_or_default();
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
        let snake = escape_like(&words.join("_"));
        let lexical_query = if words.len() > 1 {
            format!(
                "\"{}\" OR ({})",
                name,
                words
                    .iter()
                    .map(|w| format!("\"{w}\""))
                    .collect::<Vec<_>>()
                    .join(" AND ")
            )
        } else {
            format!("\"{name}\"")
        };
        if !lexical_query.is_empty() {
            nodes = paging::query(
                conn,
                &format!(
                    "SELECT {},json_extract(n.details,'$.test_role') AS test_role FROM node_search JOIN nodes n ON n.node_hash=node_search.rowid JOIN path_dictionary p ON p.path_id=n.path_id JOIN files f ON f.path=p.path WHERE node_search MATCH ?1 AND n.is_test=1 AND json_extract(n.details,'$.test_role')='test_case' AND f.is_test=1 AND n.kind IN('{}','{}','{}','{}') AND n.id!=?2 AND (n.name=?3 COLLATE NOCASE OR n.name=('test_'||?3) COLLATE NOCASE OR n.name LIKE ('%'||?4||'%') ESCAPE '\\' OR f.path LIKE ('%'||?4||'%') ESCAPE '\\') ORDER BY bm25(node_search),p.path,n.line,n.id",
                    projection::nodes_with_path("n", options.detail, "p.path"),
                    NodeKind::Function.as_str(),
                    NodeKind::Method.as_str(),
                    NodeKind::Class.as_str(),
                    NodeKind::Struct.as_str(),
                ),
                &[&lexical_query, &id, &name, &snake],
                options,
            )?;
            if nodes["total"].as_u64().is_some_and(|total| total > 0) {
                discovery_method = "lexical_fallback";
                if let Some(items) = nodes["items"].as_array_mut() {
                    for item in items {
                        item["connection"] = json!({"relation":"lexical_fallback"});
                    }
                }
            }
        }
    }
    let scope_note = if unresolved_count > 0 {
        format!(
            "indexed static dependencies; {unresolved_count} unresolved reference(s) within symbol scope may conceal dynamic test callers"
        )
    } else {
        "indexed static dependencies; no unresolved references in symbol scope".to_string()
    };
    Ok(
        json!({"selector":node,"direction":direction,"nodes":nodes,"discovery_method":discovery_method,"unresolved_references":unresolved_count,"scope":scope_note}),
    )
}

/// Batches transitive verified `calls` covering `test_case` discovery across multiple file paths in one query.
pub(crate) fn batch_verified_covering_tests_for_paths(
    conn: &Connection,
    paths: &[String],
    max_per_path: usize,
) -> Result<std::collections::BTreeMap<String, Vec<String>>> {
    let mut out: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();
    if paths.is_empty() || max_per_path == 0 {
        return Ok(out);
    }
    let paths_json = serde_json::to_string(paths)?;
    let (calls, test_case) = (EdgeKind::Calls.as_str(), TestRole::TestCase.as_str());
    let mut stmt = conn.prepare(&format!(
        "WITH RECURSIVE inbound(target_path, hash) AS ( \
            SELECT pd.path, e.src_hash FROM json_each(?1) j \
            JOIN path_dictionary pd ON pd.path = j.value \
            JOIN nodes n ON n.path_id = pd.path_id \
            JOIN edges e ON e.dst_hash = n.node_hash AND e.kind = '{calls}' \
            UNION \
            SELECT w.target_path, e.src_hash FROM inbound w \
            JOIN edges e ON e.dst_hash = w.hash AND e.kind = '{calls}' \
         ) \
         SELECT DISTINCT w.target_path, tp.path || ':' || tc.name FROM inbound w \
         JOIN nodes tc ON tc.node_hash = w.hash JOIN path_dictionary tp ON tp.path_id = tc.path_id \
         WHERE tc.is_test = 1 AND json_extract(tc.details, '$.test_role') = '{test_case}' \
         ORDER BY 1, 2"
    ))?;
    for row in stmt.query_map([paths_json], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        let (target_path, test_id) = row?;
        let entry = out.entry(target_path).or_default();
        if entry.len() < max_per_path {
            entry.push(test_id);
        }
    }
    Ok(out)
}
