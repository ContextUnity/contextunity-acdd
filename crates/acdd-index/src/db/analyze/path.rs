//! Bounded shortest and top-K typed edge-chain path tracer over `code-map.sqlite`.

use super::common::{fetch_frontier_edges, load_nodes_by_hashes, GraphEdge, NodeSummary};
use crate::db::{
    paging::{self, QueryBudget},
    reader::selectors::select_detail_with_path,
};
use crate::models::stable_hash64;
use acdd_core::response::QueryOptions;
use anyhow::{bail, Context, Result};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::cmp::Reverse;
use std::collections::{hash_map::Entry, BTreeMap, BTreeSet, BinaryHeap, HashMap, VecDeque};

const MAX_PATH_DEPTH: usize = 12;
const MAX_TOP_K_PATHS: usize = 5;
const MAX_BFS_NODES: usize = 20_000;
const MAX_PATH_STATES: usize = 20_000;

fn path_response(from: Value, to: Value, paths: Vec<Value>, generation: &str) -> Value {
    json!({
        "mode": "path", "from": from, "to": to, "reachable": !paths.is_empty(),
        "shortest_hops": paths.first().and_then(|p| p["hops"].as_u64()),
        "max_depth": MAX_PATH_DEPTH, "total_paths": paths.len(), "paths": paths, "generation": generation,
    })
}

struct ForwardBfs {
    adj: BTreeMap<i64, Vec<GraphEdge>>,
    rev_adj: HashMap<i64, Vec<i64>>,
    dist_from: HashMap<i64, usize>,
    pred: HashMap<i64, GraphEdge>,
}

fn record_bfs_visit(
    bfs: &mut ForwardBfs,
    edge: &GraphEdge,
    depth: usize,
    to_hash: i64,
    k: usize,
    next_frontier: &mut BTreeSet<i64>,
) -> Result<()> {
    let Entry::Vacant(slot) = bfs.dist_from.entry(edge.dst) else {
        return Ok(());
    };
    slot.insert(depth);
    if bfs.dist_from.len() > MAX_BFS_NODES {
        bail!("path search exceeds node budget; select a narrower symbol");
    }
    if k == 1 {
        bfs.pred.insert(edge.dst, edge.clone());
    }
    if edge.dst != to_hash && depth < MAX_PATH_DEPTH {
        next_frontier.insert(edge.dst);
    }
    Ok(())
}

fn expand_bfs_frontier(
    conn: &Connection,
    frontier: &[i64],
    depth: usize,
    to_hash: i64,
    k: usize,
    bfs: &mut ForwardBfs,
    budget: &QueryBudget<'_>,
) -> Result<Option<Vec<i64>>> {
    let mut next_frontier = BTreeSet::new();
    for edge in fetch_frontier_edges(conn, frontier, false, false, budget)? {
        if edge.src == edge.dst {
            continue;
        }
        if k == 1 && edge.dst == to_hash {
            bfs.dist_from.insert(to_hash, depth);
            bfs.pred.insert(to_hash, edge);
            return Ok(None);
        }
        record_bfs_visit(bfs, &edge, depth, to_hash, k, &mut next_frontier)?;
        if k > 1 {
            bfs.rev_adj.entry(edge.dst).or_default().push(edge.src);
            bfs.adj.entry(edge.src).or_default().push(edge);
        }
    }
    Ok(Some(next_frontier.into_iter().collect()))
}

pub(super) fn analyze_path(
    conn: &Connection,
    target: &str,
    to: Option<&str>,
    options: &QueryOptions,
    budget: &QueryBudget<'_>,
) -> Result<Value> {
    budget.check()?;
    let generation = paging::generation(conn, options)?;
    let from_sel = target.trim();
    if from_sel.is_empty() {
        bail!("path mode requires a non-empty source selector in target");
    }
    let to_sel = to
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .context("path mode requires a destination selector in 'to'")?;
    let from_node = select_detail_with_path(conn, from_sel, None, options.detail)?;
    let to_node = select_detail_with_path(conn, to_sel, None, options.detail)?;
    let from_hash = stable_hash64(from_node["id"].as_str().context("invalid source node id")?);
    let to_hash = stable_hash64(
        to_node["id"]
            .as_str()
            .context("invalid destination node id")?,
    );
    if from_hash == to_hash {
        let single = json!({"hops": 0, "nodes": [from_node], "edges": []});
        return Ok(path_response(from_node, to_node, vec![single], &generation));
    }

    let k = options.limit.clamp(1, MAX_TOP_K_PATHS);
    let mut bfs = ForwardBfs {
        adj: BTreeMap::new(),
        rev_adj: HashMap::new(),
        dist_from: HashMap::from([(from_hash, 0)]),
        pred: HashMap::new(),
    };
    let mut frontier = vec![from_hash];

    for depth in 1..=MAX_PATH_DEPTH {
        if frontier.is_empty() {
            break;
        }
        let Some(next) = expand_bfs_frontier(conn, &frontier, depth, to_hash, k, &mut bfs, budget)?
        else {
            break;
        };
        frontier = next;
    }

    if !bfs.dist_from.contains_key(&to_hash) {
        return Ok(path_response(from_node, to_node, Vec::new(), &generation));
    }

    let found = if k == 1 {
        shortest_path(&bfs.pred, from_hash, to_hash, budget)?
    } else {
        top_k_paths(
            &bfs.adj,
            &bfs.rev_adj,
            &bfs.dist_from,
            from_hash,
            to_hash,
            k,
            budget,
        )?
    };

    let unique: Vec<i64> = found
        .iter()
        .flat_map(|(n, _)| n.iter().copied())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let node_map = load_nodes_by_hashes(conn, &unique, budget)?;
    let paths_json: Vec<Value> = found
        .into_iter()
        .map(|(nodes, edges)| {
            json!({
                "hops": edges.len(),
                "nodes": nodes.iter().filter_map(|h| node_map.get(h).map(NodeSummary::to_json)).collect::<Vec<_>>(),
                "edges": edges.iter().map(|e| json!({"src": node_map.get(&e.src).map_or("", |n| n.id.as_str()), "dst": node_map.get(&e.dst).map_or("", |n| n.id.as_str()), "kind": e.kind, "path": e.path, "line": e.line, "occurrence_count": e.occurrence_count})).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(path_response(from_node, to_node, paths_json, &generation))
}

type PathChain = (Vec<i64>, Vec<GraphEdge>);

fn shortest_path(
    pred: &HashMap<i64, GraphEdge>,
    from_hash: i64,
    to_hash: i64,
    budget: &QueryBudget<'_>,
) -> Result<Vec<PathChain>> {
    let mut nodes_path = vec![to_hash];
    let mut edges_path = Vec::new();
    let mut cur = to_hash;
    while let Some(edge) = pred.get(&cur).filter(|_| cur != from_hash) {
        budget.check()?;
        cur = edge.src;
        nodes_path.push(cur);
        edges_path.push(edge.clone());
    }
    if cur != from_hash {
        return Ok(Vec::new());
    }
    nodes_path.reverse();
    edges_path.reverse();
    Ok(vec![(nodes_path, edges_path)])
}

fn compute_reverse_distances(
    rev_adj: &HashMap<i64, Vec<i64>>,
    dist_from: &HashMap<i64, usize>,
    to_hash: i64,
    budget: &QueryBudget<'_>,
) -> Result<HashMap<i64, usize>> {
    let mut dist_to: HashMap<i64, usize> = HashMap::from([(to_hash, 0)]);
    let mut rev_queue = VecDeque::from([to_hash]);
    while let Some(cur) = rev_queue.pop_front() {
        budget.check()?;
        let next_d = dist_to[&cur] + 1;
        for &prev in rev_adj.get(&cur).into_iter().flatten() {
            if !dist_to.contains_key(&prev)
                && dist_from
                    .get(&prev)
                    .is_some_and(|d| d + next_d <= MAX_PATH_DEPTH)
            {
                dist_to.insert(prev, next_d);
                rev_queue.push_back(prev);
            }
        }
    }
    Ok(dist_to)
}

fn top_k_paths(
    adj: &BTreeMap<i64, Vec<GraphEdge>>,
    rev_adj: &HashMap<i64, Vec<i64>>,
    dist_from: &HashMap<i64, usize>,
    from_hash: i64,
    to_hash: i64,
    k: usize,
    budget: &QueryBudget<'_>,
) -> Result<Vec<PathChain>> {
    let dist_to = compute_reverse_distances(rev_adj, dist_from, to_hash, budget)?;

    // Order equal f-scores by ascending remaining distance so search drives straight to `to_hash`.
    type State = (usize, usize, Vec<i64>, Vec<GraphEdge>);
    let mut heap: BinaryHeap<Reverse<State>> = dist_to
        .get(&from_hash)
        .map(|&r| Reverse((r, r, vec![from_hash], Vec::new())))
        .into_iter()
        .collect();
    let mut created_states = 1usize;
    let mut found = Vec::new();

    while let Some(Reverse((f_score, _rem, nodes_path, edges_path))) = heap.pop() {
        budget.check()?;
        if f_score > MAX_PATH_DEPTH {
            break;
        }
        let current = *nodes_path.last().expect("non-empty path");
        if current == to_hash {
            found.push((nodes_path, edges_path));
            if found.len() >= k {
                break;
            }
            continue;
        }
        let next_hops = edges_path.len() + 1;
        for edge in adj.get(&current).into_iter().flatten() {
            let Some(&rem) = dist_to.get(&edge.dst) else {
                continue;
            };
            if nodes_path.contains(&edge.dst) || next_hops + rem > MAX_PATH_DEPTH {
                continue;
            }
            created_states += 1;
            if created_states > MAX_PATH_STATES {
                bail!("path search exceeds state budget; narrow the selector or limit");
            }
            let (mut next_n, mut next_e) = (nodes_path.clone(), edges_path.clone());
            next_n.push(edge.dst);
            next_e.push(edge.clone());
            heap.push(Reverse((next_hops + rem, rem, next_n, next_e)));
        }
    }
    Ok(found)
}
